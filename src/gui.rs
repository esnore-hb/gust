use std::{collections::BTreeMap, io, time::Duration};

use chrono::Local;
use ratatui::{
    DefaultTerminal, Frame,
    crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph, Tabs, Wrap},
};
use similar::{ChangeTag, TextDiff};

use crate::{
    hash::{GitObject, HashStrategy},
    objects::{Blob, Commit, EntryKind, Meta, Tree},
    refs::{Head, RefStore},
    repo::{commit::create_commit, log::first_parent_log},
    store::ObjectStore,
    workdir::{FileKind, WorkDir, WorkDirMut, join_path},
};

const TIP: &str = "tip";
const MAX_DIFF_LINES: usize = 400;
const MAX_LIST: usize = 12;

type Res<T> = Result<T, String>;

fn es<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

fn bold(c: Color) -> Style {
    Style::new().fg(c).add_modifier(Modifier::BOLD)
}

fn title_of(msg: &str) -> &str {
    msg.lines().next().unwrap_or("").trim()
}

fn short<H: HashStrategy>(d: &H::Digest) -> String {
    let mut s = hex::encode(d.as_ref());
    s.truncate(7);
    s
}

fn kv(k: &str, v: String) -> Line<'static> {
    Line::from(vec![Span::styled(format!("{k:<9}"), dim()), Span::raw(v)])
}

fn heading(t: &str, c: Color) -> Line<'static> {
    Line::styled(t.to_owned(), bold(c))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Added,
    Modified,
    Deleted,
}

impl Kind {
    fn sym(self) -> char {
        match self {
            Kind::Added => '+',
            Kind::Modified => '~',
            Kind::Deleted => '-',
        }
    }
    fn color(self) -> Color {
        match self {
            Kind::Added => Color::Green,
            Kind::Modified => Color::Yellow,
            Kind::Deleted => Color::Red,
        }
    }
    fn idx(self) -> usize {
        match self {
            Kind::Added => 0,
            Kind::Modified => 1,
            Kind::Deleted => 2,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Kind::Added => "nuevo",
            Kind::Modified => "modificado",
            Kind::Deleted => "borrado",
        }
    }
}

struct Change {
    path: String,
    kind: Kind,
}

struct Point<H: HashStrategy> {
    id: H::Digest,
    commit: Commit<H>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Changes,
    History,
}

#[derive(Clone, Copy)]
enum Action {
    Commit,
    Goto(usize),
    Discard,
}

struct PlanModal {
    action: Action,
    title: String,
    git: String,
    what: Vec<String>,
    warns: Vec<String>,
    before: Vec<Line<'static>>,
    after: Vec<Line<'static>>,
    files: Vec<Line<'static>>,
    need_y: bool,
    input_title: String,
    input_desc: String,
    field: usize,
    error: Option<String>,
    scroll: u16,
}

enum Modal {
    Help,
    Plan(Box<PlanModal>),
}

fn diff_maps<D: PartialEq>(old: &BTreeMap<String, D>, new: &BTreeMap<String, D>) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, digest) in new {
        match old.get(path) {
            None => out.push(Change {
                path: path.clone(),
                kind: Kind::Added,
            }),
            Some(prev) if prev != digest => out.push(Change {
                path: path.clone(),
                kind: Kind::Modified,
            }),
            _ => {}
        }
    }
    for path in old.keys() {
        if !new.contains_key(path) {
            out.push(Change {
                path: path.clone(),
                kind: Kind::Deleted,
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn summary(changes: &[Change]) -> String {
    let count = |k: Kind| changes.iter().filter(|c| c.kind == k).count();
    format!(
        "+{} ~{} -{}",
        count(Kind::Added),
        count(Kind::Modified),
        count(Kind::Deleted)
    )
}

fn change_list(changes: &[Change], verbs: [&str; 3]) -> Vec<Line<'static>> {
    if changes.is_empty() {
        return vec![Line::styled("(ningún archivo)", dim())];
    }
    let mut out: Vec<Line<'static>> = changes
        .iter()
        .take(MAX_LIST)
        .map(|c| {
            Line::from(vec![
                Span::styled(
                    format!("{} ", c.kind.sym()),
                    Style::new().fg(c.kind.color()),
                ),
                Span::raw(c.path.clone()),
                Span::styled(format!("  {}", verbs[c.kind.idx()]), dim()),
            ])
        })
        .collect();
    if changes.len() > MAX_LIST {
        out.push(Line::styled(
            format!("… y {} más", changes.len() - MAX_LIST),
            dim(),
        ));
    }
    out
}

fn track(total: usize, cur: usize) -> Line<'static> {
    if total == 0 {
        return Line::styled("(sin puntos todavía)", dim());
    }
    let (lo, hi) = if total <= 24 {
        (1, total)
    } else {
        let lo = cur.saturating_sub(12).clamp(1, total - 23);
        (lo, lo + 23)
    };
    let mut spans = Vec::new();
    if lo > 1 {
        spans.push(Span::styled("… ", dim()));
    }
    for n in lo..=hi {
        if n > lo {
            spans.push(Span::styled("─", dim()));
        }
        spans.push(if n == cur {
            Span::styled("●", bold(Color::Green))
        } else if n > cur {
            Span::styled("◌", dim())
        } else {
            Span::raw("○")
        });
    }
    if hi < total {
        spans.push(Span::styled(" …", dim()));
    }
    Line::from(spans)
}

fn render_diff(old: Option<&[u8]>, new: Option<&[u8]>) -> Vec<Line<'static>> {
    let (Ok(o), Ok(n)) = (
        std::str::from_utf8(old.unwrap_or(&[])),
        std::str::from_utf8(new.unwrap_or(&[])),
    ) else {
        return vec![Line::styled(
            "(archivo binario: no se muestra el contenido)",
            dim(),
        )];
    };
    let diff = TextDiff::from_lines(o, n);
    let mut out: Vec<Line<'static>> = Vec::new();
    for (gi, group) in diff.grouped_ops(2).iter().enumerate() {
        if gi > 0 {
            out.push(Line::styled("  ···", dim()));
        }
        for op in group {
            for ch in diff.iter_changes(op) {
                let (sign, color) = match ch.tag() {
                    ChangeTag::Delete => ('-', Color::Red),
                    ChangeTag::Insert => ('+', Color::Green),
                    ChangeTag::Equal => (' ', Color::Gray),
                };
                let text = ch.value().trim_end_matches(['\n', '\r']).to_owned();
                out.push(Line::styled(
                    format!("{sign} {text}"),
                    Style::new().fg(color),
                ));
                if out.len() >= MAX_DIFF_LINES {
                    out.push(Line::styled("… (diff truncado)", dim()));
                    return out;
                }
            }
        }
    }
    if out.is_empty() {
        out.push(Line::styled("(sin diferencias de contenido)", dim()));
    }
    out
}

fn blob_bytes<H: HashStrategy, S: ObjectStore>(store: &S, d: &H::Digest) -> Res<Vec<u8>> {
    store
        .read::<Blob<H>>(d)
        .map(|blob| blob.content().to_vec())
        .map_err(es)
}

fn flatten_into<H: HashStrategy, S: ObjectStore>(
    store: &S,
    root: &H::Digest,
    prefix: &str,
    out: &mut BTreeMap<String, H::Digest>,
) -> Res<()> {
    let tree: Tree<H> = store.read(root).map_err(es)?;
    for e in tree.entries {
        let path = join_path(prefix, &e.name);
        match e.kind {
            EntryKind::Blob => {
                out.insert(path, e.hash);
            }
            EntryKind::Tree => flatten_into::<H, S>(store, &e.hash, &path, out)?,
        }
    }
    Ok(())
}

fn flatten_root<H: HashStrategy, S: ObjectStore>(
    store: &S,
    root: &H::Digest,
) -> Res<BTreeMap<String, H::Digest>> {
    let mut out = BTreeMap::new();
    flatten_into::<H, S>(store, root, "", &mut out)?;
    Ok(out)
}

fn scan<H: HashStrategy, W: WorkDir>(
    wd: &W,
    dir: &str,
    out: &mut BTreeMap<String, H::Digest>,
) -> Res<()> {
    for item in wd.read_dir(dir).map_err(es)? {
        let path = join_path(dir, &item.name);
        match item.kind {
            FileKind::File => {
                let bytes = wd.read_file(&path).map_err(es)?;
                out.insert(path, Blob::<H>::new(bytes).id());
            }
            FileKind::Dir => scan::<H, W>(wd, &path, out)?,
        }
    }
    Ok(())
}

fn step(state: &mut ListState, len: usize, delta: isize) -> bool {
    if len == 0 {
        state.select(None);
        return false;
    }
    let cur = state.selected().unwrap_or(0) as isize;
    let next = (cur + delta).clamp(0, len as isize - 1) as usize;
    let changed = state.selected() != Some(next);
    state.select(Some(next));
    changed
}

struct App<'a, H: HashStrategy, S, R, W> {
    store: &'a mut S,
    refs: &'a mut R,
    wd: &'a mut W,
    branch: String,
    timeline: Vec<Point<H>>,
    cur: Option<usize>,
    base: BTreeMap<String, H::Digest>,
    wd_files: BTreeMap<String, H::Digest>,
    changes: Vec<Change>,
    tab: Tab,
    changes_state: ListState,
    history_state: ListState,
    change_lines: Vec<Line<'static>>,
    detail_summary: Vec<Line<'static>>,
    detail_full: Vec<Line<'static>>,
    detail_mode: bool,
    scroll: u16,
    modal: Option<Modal>,
    status: Option<(String, bool)>,
}

pub fn run<H, S, R, W>(store: &mut S, refs: &mut R, workdir: &mut W) -> io::Result<()>
where
    H: HashStrategy,
    S: ObjectStore,
    R: RefStore<H>,
    W: WorkDirMut,
{
    let mut app = App::<H, S, R, W> {
        store,
        refs,
        wd: workdir,
        branch: String::new(),
        timeline: Vec::new(),
        cur: None,
        base: BTreeMap::new(),
        wd_files: BTreeMap::new(),
        changes: Vec::new(),
        tab: Tab::Changes,
        changes_state: ListState::default(),
        history_state: ListState::default(),
        change_lines: Vec::new(),
        detail_summary: Vec::new(),
        detail_full: Vec::new(),
        detail_mode: false,
        scroll: 0,
        modal: None,
        status: None,
    };
    app.reload();
    let mut terminal = ratatui::init();
    let res = app.event_loop(&mut terminal);
    ratatui::restore();
    res
}

impl<H, S, R, W> App<'_, H, S, R, W>
where
    H: HashStrategy,
    S: ObjectStore,
    R: RefStore<H>,
    W: WorkDirMut,
{
    fn event_loop(&mut self, term: &mut DefaultTerminal) -> io::Result<()> {
        loop {
            term.draw(|f| self.draw(f))?;
            if event::poll(Duration::from_millis(1000))? {
                if let Event::Key(key) = event::read()?
                    && key.kind == KeyEventKind::Press
                    && self.on_key(key)
                {
                    return Ok(());
                }
            } else if self.modal.is_none() {
                self.tick();
            }
        }
    }

    fn tick(&mut self) {
        match self.rescan() {
            Ok(true) => self.rebuild_changes(),
            Ok(false) => {}
            Err(error) => self.status = Some((error, true)),
        }
    }

    fn reload(&mut self) {
        if let Err(e) = self.try_reload() {
            self.status = Some((e, true));
        }
    }

    fn walk(&self, start: H::Digest) -> Res<Vec<Point<H>>> {
        first_parent_log::<H, S>(&*self.store, Some(start))
            .map(|r| r.map(|(id, commit)| Point { id, commit }).map_err(es))
            .collect()
    }

    fn try_reload(&mut self) -> Res<()> {
        let head = self.refs.resolve_head().map_err(es)?;
        self.branch = match self.refs.get_head().map_err(es)? {
            Head::Branch(name) => name,
        };
        let tip = self.refs.get_ref(TIP).map_err(es)?;

        let mut timeline = Vec::new();
        let mut cur = None;
        if let Some(h) = head {
            let start = tip.clone().unwrap_or_else(|| h.clone());
            timeline = self.walk(start)?;
            cur = timeline.iter().position(|p| p.id == h);
            if cur.is_none() {
                timeline = self.walk(h)?;
                cur = Some(0);
            }
            if tip.as_ref() != Some(&timeline[0].id) {
                let new_tip = timeline[0].id.clone();
                self.refs
                    .compare_and_swap(
                        TIP,
                        tip.as_ref(),
                        Some(new_tip),
                        "gust: sincroniza la punta",
                    )
                    .map_err(es)?;
            }
        }
        self.timeline = timeline;
        self.cur = cur;
        self.base = match self.cur {
            Some(i) => flatten_root::<H, S>(&*self.store, &self.timeline[i].commit.root_hash)?,
            None => BTreeMap::new(),
        };
        self.rescan()?;
        self.rebuild_changes();
        self.history_state.select(if self.timeline.is_empty() {
            None
        } else {
            Some(self.cur.unwrap_or(0))
        });
        self.load_detail();
        Ok(())
    }

    fn rescan(&mut self) -> Res<bool> {
        let mut files = BTreeMap::new();
        scan::<H, W>(&*self.wd, "", &mut files)?;
        let changed = files != self.wd_files;
        self.wd_files = files;
        Ok(changed)
    }

    fn rebuild_changes(&mut self) {
        self.changes = diff_maps(&self.base, &self.wd_files);
        if self.changes.is_empty() {
            self.changes_state.select(None);
        } else {
            let i = self
                .changes_state
                .selected()
                .unwrap_or(0)
                .min(self.changes.len() - 1);
            self.changes_state.select(Some(i));
        }
        self.load_change_diff();
    }

    fn load_change_diff(&mut self) {
        self.scroll = 0;
        self.change_lines.clear();
        let Some(ch) = self
            .changes_state
            .selected()
            .and_then(|i| self.changes.get(i))
        else {
            return;
        };
        let old = match self.base.get(&ch.path) {
            Some(digest) => match blob_bytes::<H, S>(&*self.store, digest) {
                Ok(bytes) => Some(bytes),
                Err(error) => {
                    self.status = Some((error, true));
                    return;
                }
            },
            None => None,
        };
        let new = if ch.kind == Kind::Deleted {
            None
        } else {
            match self.wd.read_file(&ch.path) {
                Ok(bytes) => Some(bytes),
                Err(error) => {
                    self.status = Some((es(error), true));
                    return;
                }
            }
        };
        self.change_lines = render_diff(old.as_deref(), new.as_deref());
    }

    fn load_detail(&mut self) {
        self.scroll = 0;
        let Some(i) = self.history_state.selected() else {
            self.detail_summary.clear();
            self.detail_full.clear();
            return;
        };
        match self.build_detail(i) {
            Ok((s, f)) => {
                self.detail_summary = s;
                self.detail_full = f;
            }
            Err(e) => {
                self.detail_summary = vec![Line::styled(e.clone(), bold(Color::Red))];
                self.detail_full = vec![Line::styled(e, bold(Color::Red))];
            }
        }
    }

    fn build_detail(&self, i: usize) -> Res<(Vec<Line<'static>>, Vec<Line<'static>>)> {
        let st: &S = &*self.store;
        let p = &self.timeline[i];
        let new_files = flatten_root::<H, S>(st, &p.commit.root_hash)?;
        let old_files = match p.commit.parents.first() {
            Some(parent) => {
                let prev: Commit<H> = st.read(parent).map_err(es)?;
                flatten_root::<H, S>(st, &prev.root_hash)?
            }
            None => BTreeMap::new(),
        };
        let changes = diff_maps(&old_files, &new_files);
        let n = self.timeline.len() - i;
        let rel = match self.cur {
            Some(c) if i == c => "● estás aquí",
            Some(c) if i < c => "◌ adelante: puedes avanzar hasta aquí",
            _ => "○ atrás: puedes volver aquí",
        };
        let date = p
            .commit
            .meta
            .fields
            .get("date")
            .cloned()
            .unwrap_or_else(|| "sin fecha".into());
        let parent = match p.commit.parents.first() {
            Some(x) => short::<H>(x),
            None => "— (punto raíz)".into(),
        };
        let mut head = vec![
            Line::styled(
                format!("#{n}  {}", title_of(&p.commit.message)),
                bold(Color::White),
            ),
            kv("id", hex::encode(p.id.as_ref())),
            kv("fecha", date),
            kv("padre", parent),
            kv("posición", rel.into()),
            Line::raw(""),
            heading(
                &format!(
                    "Archivos tocados: {} ({})",
                    changes.len(),
                    summary(&changes)
                ),
                Color::Cyan,
            ),
        ];
        head.extend(change_list(
            &changes,
            ["se agregó", "se modificó", "se eliminó"],
        ));

        let mut short_view = head.clone();
        short_view.push(Line::raw(""));
        short_view.push(Line::styled(
            "Pulsa v para ver el detalle línea por línea.",
            dim(),
        ));

        let mut full = head;
        let body: Vec<&str> = p.commit.message.lines().skip(1).collect();
        if body.iter().any(|l| !l.trim().is_empty()) {
            full.push(Line::raw(""));
            full.push(heading("Descripción", Color::Cyan));
            full.extend(body.iter().map(|l| Line::raw((*l).to_owned())));
        }
        for c in &changes {
            full.push(Line::raw(""));
            full.push(Line::styled(
                format!("━━ {} {}", c.kind.sym(), c.path),
                bold(c.kind.color()),
            ));
            let old = old_files
                .get(&c.path)
                .map(|d| blob_bytes::<H, S>(st, d))
                .transpose()?;
            let new = new_files
                .get(&c.path)
                .map(|d| blob_bytes::<H, S>(st, d))
                .transpose()?;
            full.extend(render_diff(old.as_deref(), new.as_deref()));
        }
        Ok((short_view, full))
    }

    fn cur_label(&self) -> String {
        match self.cur {
            Some(c) => format!(
                "#{} «{}»",
                self.timeline.len() - c,
                title_of(&self.timeline[c].commit.message)
            ),
            None => "(ninguno)".into(),
        }
    }

    fn plan_commit(&self) -> PlanModal {
        let total = self.timeline.len();
        let n_cur = self.cur.map_or(0, |c| total - c);
        let orphans = self.cur.unwrap_or(0);
        let mut warns = Vec::new();
        if orphans > 0 {
            warns.push(format!(
                "Estás {orphans} punto(s) detrás de la punta. Al guardar, la historia continúa desde aquí y esos {orphans} punto(s) de adelante dejan de ser alcanzables con avanzar."
            ));
        }
        PlanModal {
            action: Action::Commit,
            title: "Guardar punto".into(),
            git: "git add -A\ngit commit -m \"<título>\"".into(),
            what: vec![
                "Toma una foto (snapshot) de todos los archivos de la carpeta tal como están ahora.".into(),
                "Guarda cada contenido nuevo como objeto (blob) y arma el árbol (tree) del proyecto.".into(),
                "Crea un punto (commit) que apunta al anterior y mueve la rama a él.".into(),
                "No hay zona de preparación (staging): se guarda todo lo que ves en Cambios.".into(),
            ],
            warns,
            before: vec![
                track(total, n_cur),
                Line::raw(format!("Rama en: {}", self.cur_label())),
                Line::raw(format!("Sin guardar: {}", summary(&self.changes))),
            ],
            after: vec![
                track(n_cur + 1, n_cur + 1),
                Line::raw("Rama en: el punto nuevo".to_owned()),
                Line::raw("Sin guardar: +0 ~0 -0"),
            ],
            files: change_list(&self.changes, ["se agrega", "se actualiza", "se elimina"]),
            need_y: false,
            input_title: String::new(),
            input_desc: String::new(),
            field: 0,
            error: None,
            scroll: 0,
        }
    }

    fn plan_goto(&self, target: usize) -> Res<PlanModal> {
        let total = self.timeline.len();
        let cur = self
            .cur
            .ok_or_else(|| "no hay puntos todavía".to_string())?;
        let tp = &self.timeline[target];
        let tfiles = flatten_root::<H, S>(&*self.store, &tp.commit.root_hash)?;
        let effects = diff_maps(&self.wd_files, &tfiles);
        let back = target > cur;
        let (n_t, n_c) = (total - target, total - cur);
        let t_title = title_of(&tp.commit.message);
        let mut what = vec![
            format!("Reescribe la carpeta para que quede idéntica al punto #{n_t} «{t_title}»."),
            format!("Mueve la rama «{}» a ese punto.", self.branch),
        ];
        if back {
            what.push("No borra nada del historial: los puntos de adelante siguen guardados y puedes volver con avanzar.".into());
            what.push("Si guardas un punto nuevo estando atrás, la historia sigue desde allí y los de adelante se descartan.".into());
        } else {
            what.push(
                "Recorre hacia adelante la historia ya guardada; no crea puntos nuevos.".into(),
            );
        }
        let mut warns = Vec::new();
        if !self.changes.is_empty() {
            warns.push(format!(
                "Hay {} cambio(s) sin guardar ({}). Se perderán al reescribir la carpeta.",
                self.changes.len(),
                summary(&self.changes)
            ));
        }
        Ok(PlanModal {
            action: Action::Goto(target),
            title: if back {
                format!("Retroceder al punto #{n_t}")
            } else {
                format!("Avanzar al punto #{n_t}")
            },
            git: format!("git reset --hard {}", short::<H>(&tp.id)),
            what,
            warns,
            before: vec![
                track(total, n_c),
                Line::raw(format!("Rama en: {}", self.cur_label())),
                Line::raw(if self.changes.is_empty() {
                    "Carpeta: igual al punto actual".to_owned()
                } else {
                    format!("Carpeta: {} cambio(s) sin guardar", self.changes.len())
                }),
            ],
            after: vec![
                track(total, n_t),
                Line::raw(format!("Rama en: #{n_t} «{t_title}»")),
                Line::raw("Carpeta: idéntica a ese punto".to_owned()),
                Line::raw(format!("Puntos adelante: {target} · atrás: {}", n_t - 1)),
            ],
            files: change_list(&effects, ["se crea", "se restaura", "se borra"]),
            need_y: !self.changes.is_empty(),
            input_title: String::new(),
            input_desc: String::new(),
            field: 0,
            error: None,
            scroll: 0,
        })
    }

    fn plan_discard(&self) -> PlanModal {
        let total = self.timeline.len();
        let n_c = self.cur.map_or(0, |c| total - c);
        let effects = diff_maps(&self.wd_files, &self.base);
        PlanModal {
            action: Action::Discard,
            title: "Descartar cambios sin guardar".into(),
            git: "git restore .\ngit clean -fd".into(),
            what: vec![
                "Devuelve cada archivo modificado o borrado a como estaba en el punto actual."
                    .into(),
                "Elimina los archivos nuevos que aún no están guardados.".into(),
                "La historia no cambia: la rama sigue en el mismo punto.".into(),
            ],
            warns: vec!["No se puede deshacer: lo no guardado se pierde para siempre.".into()],
            before: vec![
                track(total, n_c),
                Line::raw(format!(
                    "Carpeta: {} cambio(s) sin guardar ({})",
                    self.changes.len(),
                    summary(&self.changes)
                )),
            ],
            after: vec![
                track(total, n_c),
                Line::raw("Carpeta: idéntica al punto actual".to_owned()),
            ],
            files: change_list(&effects, ["se crea", "se restaura", "se borra"]),
            need_y: true,
            input_title: String::new(),
            input_desc: String::new(),
            field: 0,
            error: None,
            scroll: 0,
        }
    }

    fn open_commit(&mut self) {
        if self.changes.is_empty() {
            self.status = Some((
                "No hay cambios: la carpeta ya es igual al punto actual.".into(),
                false,
            ));
        } else {
            self.modal = Some(Modal::Plan(Box::new(self.plan_commit())));
        }
    }

    fn open_discard(&mut self) {
        if self.changes.is_empty() {
            self.status = Some(("No hay cambios que descartar.".into(), false));
        } else if self.cur.is_none() {
            self.status = Some(("Aún no hay puntos a los que volver.".into(), true));
        } else {
            self.modal = Some(Modal::Plan(Box::new(self.plan_discard())));
        }
    }

    fn open_goto(&mut self, target: usize) {
        if Some(target) == self.cur {
            self.status = Some(("Ya estás en ese punto.".into(), false));
            return;
        }
        match self.plan_goto(target) {
            Ok(p) => self.modal = Some(Modal::Plan(Box::new(p))),
            Err(e) => self.status = Some((e, true)),
        }
    }

    fn materialize(&mut self, t: usize) -> Res<()> {
        let target = flatten_root::<H, S>(&*self.store, &self.timeline[t].commit.root_hash)?;
        let mut current = BTreeMap::new();
        scan::<H, W>(&*self.wd, "", &mut current)?;
        for path in current.keys() {
            if !target.contains_key(path) {
                self.wd.remove_file(path).map_err(es)?;
            }
        }
        for (path, d) in &target {
            if current.get(path) != Some(d) {
                let blob: Blob<H> = self.store.read(d).map_err(es)?;
                self.wd.write_file(path, blob.content()).map_err(es)?;
            }
        }
        Ok(())
    }

    fn execute(&mut self, p: &PlanModal) -> Res<String> {
        match p.action {
            Action::Commit => {
                let title = p.input_title.trim();
                let desc = p.input_desc.trim();
                let message = if desc.is_empty() {
                    title.to_owned()
                } else {
                    format!("{title}\n\n{desc}")
                };
                let index = self.wd.snapshot::<H, S>(self.store).map_err(es)?;
                let meta = Meta {
                    fields: BTreeMap::from([(
                        "date".to_owned(),
                        Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    )]),
                };
                let id = create_commit::<H, S, R>(self.store, self.refs, &index, &message, meta)
                    .map_err(es)?;
                let old_tip = self.refs.get_ref(TIP).map_err(es)?;
                self.refs
                    .compare_and_swap(TIP, old_tip.as_ref(), Some(id.clone()), "gust: nueva punta")
                    .map_err(es)?;
                Ok(format!("Punto guardado: {} «{title}»", short::<H>(&id)))
            }
            Action::Goto(t) => {
                self.materialize(t)?;
                let id = self.timeline[t].id.clone();
                let label = short::<H>(&id);
                let old = self.refs.resolve_head().map_err(es)?;
                self.refs
                    .advance_head(old.as_ref(), id, &format!("gust: ir a {label}"))
                    .map_err(es)?;
                Ok(format!(
                    "Ahora estás en el punto #{}",
                    self.timeline.len() - t
                ))
            }
            Action::Discard => {
                let c = self
                    .cur
                    .ok_or_else(|| "no hay puntos todavía".to_string())?;
                self.materialize(c)?;
                Ok("Cambios descartados: la carpeta es igual al punto actual".into())
            }
        }
    }

    fn apply(&mut self, p: &PlanModal) {
        match self.execute(p) {
            Ok(msg) => {
                self.reload();
                if self.status.is_none() {
                    self.status = Some((msg, false));
                }
            }
            Err(e) => {
                self.reload();
                self.status = Some((e, true));
            }
        }
    }

    fn panel_len(&self) -> usize {
        match self.tab {
            Tab::Changes => self.change_lines.len(),
            Tab::History if self.detail_mode => self.detail_full.len(),
            Tab::History => self.detail_summary.len(),
        }
    }

    fn move_sel(&mut self, delta: isize) {
        match self.tab {
            Tab::Changes => {
                if step(&mut self.changes_state, self.changes.len(), delta) {
                    self.load_change_diff();
                }
            }
            Tab::History => {
                if step(&mut self.history_state, self.timeline.len(), delta) {
                    self.load_detail();
                }
            }
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return true;
        }
        if let Some(m) = self.modal.take() {
            self.modal_key(m, key);
            return false;
        }
        self.status = None;
        match key.code {
            KeyCode::Char('q') => return true,
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                self.tab = if self.tab == Tab::Changes {
                    Tab::History
                } else {
                    Tab::Changes
                };
                self.scroll = 0;
            }
            KeyCode::Up => self.move_sel(-1),
            KeyCode::Down => self.move_sel(1),
            KeyCode::Home => self.move_sel(isize::MIN / 2),
            KeyCode::End => self.move_sel(isize::MAX / 2),
            KeyCode::PageDown => {
                let max = self.panel_len().saturating_sub(1) as u16;
                self.scroll = (self.scroll + 10).min(max);
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Enter => match self.tab {
                Tab::Changes => self.open_commit(),
                Tab::History => {
                    if let Some(i) = self.history_state.selected() {
                        self.open_goto(i);
                    }
                }
            },
            KeyCode::Char('g') => self.open_commit(),
            KeyCode::Char('d') => self.open_discard(),
            KeyCode::Char('v') => {
                self.detail_mode = !self.detail_mode;
                self.scroll = 0;
            }
            KeyCode::Char('[') => match self.cur {
                Some(c) if c + 1 < self.timeline.len() => self.open_goto(c + 1),
                Some(_) => self.status = Some(("Ya estás en el primer punto.".into(), false)),
                None => self.status = Some(("Aún no hay puntos.".into(), false)),
            },
            KeyCode::Char(']') => match self.cur {
                Some(c) if c > 0 => self.open_goto(c - 1),
                Some(_) => {
                    self.status =
                        Some(("Ya estás en la punta: no hay nada adelante.".into(), false))
                }
                None => self.status = Some(("Aún no hay puntos.".into(), false)),
            },
            KeyCode::Char('r') => {
                self.reload();
                if self.status.is_none() {
                    self.status = Some(("Actualizado.".into(), false));
                }
            }
            KeyCode::Char('?') | KeyCode::F(1) => self.modal = Some(Modal::Help),
            _ => {}
        }
        false
    }

    fn modal_key(&mut self, m: Modal, key: KeyEvent) {
        match m {
            Modal::Help => {
                let close = matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') | KeyCode::Char('?')
                );
                if !close {
                    self.modal = Some(Modal::Help);
                }
            }
            Modal::Plan(mut p) => {
                let is_commit = matches!(p.action, Action::Commit);
                let mut done = false;
                match key.code {
                    KeyCode::Esc => done = true,
                    KeyCode::PageDown => p.scroll = p.scroll.saturating_add(5),
                    KeyCode::PageUp => p.scroll = p.scroll.saturating_sub(5),
                    KeyCode::Enter if is_commit => {
                        if p.input_title.trim().is_empty() {
                            p.error = Some("Escribe un título para el punto.".into());
                        } else {
                            self.apply(&p);
                            done = true;
                        }
                    }
                    KeyCode::Enter if !p.need_y => {
                        self.apply(&p);
                        done = true;
                    }
                    KeyCode::Char('y') | KeyCode::Char('Y') if p.need_y => {
                        self.apply(&p);
                        done = true;
                    }
                    KeyCode::Tab if is_commit => p.field = 1 - p.field,
                    KeyCode::Backspace if is_commit => {
                        let s = if p.field == 0 {
                            &mut p.input_title
                        } else {
                            &mut p.input_desc
                        };
                        s.pop();
                    }
                    KeyCode::Char(c) if is_commit => {
                        p.error = None;
                        let s = if p.field == 0 {
                            &mut p.input_title
                        } else {
                            &mut p.input_desc
                        };
                        if s.chars().count() < 200 {
                            s.push(c);
                        }
                    }
                    _ => {}
                }
                if !done {
                    self.modal = Some(Modal::Plan(p));
                }
            }
        }
    }

    fn draw(&mut self, f: &mut Frame) {
        let area = f.area();
        let [head, body, foot] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(2),
        ])
        .areas(area);
        self.draw_header(f, head);
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)])
                .areas(body);
        match self.tab {
            Tab::Changes => self.draw_changes(f, left, right),
            Tab::History => self.draw_history(f, left, right),
        }
        self.draw_footer(f, foot);
        if let Some(m) = &self.modal {
            match m {
                Modal::Help => draw_help(f, area),
                Modal::Plan(p) => draw_plan(f, area, p),
            }
        }
    }

    fn draw_header(&self, f: &mut Frame, area: Rect) {
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .title(" gust · control de versiones explicado ");
        let inner = block.inner(area);
        f.render_widget(block, area);
        let [l, r] = Layout::horizontal([Constraint::Length(34), Constraint::Min(10)]).areas(inner);
        let tabs = Tabs::new(vec![
            format!("Cambios ({})", self.changes.len()),
            format!("Historial ({})", self.timeline.len()),
        ])
        .select(if self.tab == Tab::Changes { 0 } else { 1 })
        .highlight_style(bold(Color::Cyan))
        .divider("│");
        f.render_widget(tabs, l);

        let total = self.timeline.len();
        let mut spans = vec![Span::raw(format!("rama {} · ", self.branch))];
        match self.cur {
            Some(c) => {
                spans.push(Span::raw(format!("punto #{} de {}", total - c, total)));
                if c > 0 {
                    spans.push(Span::styled(
                        format!(" · ◌ {c} adelante"),
                        Style::new().fg(Color::Magenta),
                    ));
                }
            }
            None => spans.push(Span::raw("sin puntos")),
        }
        spans.push(Span::raw(" · "));
        spans.push(if self.changes.is_empty() {
            Span::styled("✓ todo guardado", Style::new().fg(Color::Green))
        } else {
            Span::styled(
                format!("● {} sin guardar", self.changes.len()),
                Style::new().fg(Color::Yellow),
            )
        });
        f.render_widget(Paragraph::new(Line::from(spans)).right_aligned(), r);
    }

    fn draw_changes(&mut self, f: &mut Frame, left: Rect, right: Rect) {
        let block = Block::bordered().title(" Cambios sin guardar ");
        if self.changes.is_empty() {
            let msg = if self.timeline.is_empty() {
                "La carpeta está vacía y aún no hay puntos.\nCrea archivos y aparecerán aquí."
            } else {
                "✓ Todo guardado.\nLa carpeta es igual al punto actual.\nEdita archivos y aparecerán aquí."
            };
            f.render_widget(
                Paragraph::new(msg).block(block).wrap(Wrap { trim: false }),
                left,
            );
        } else {
            let items: Vec<ListItem<'static>> = self
                .changes
                .iter()
                .map(|c| {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("{} ", c.kind.sym()), bold(c.kind.color())),
                        Span::raw(c.path.clone()),
                        Span::styled(format!("  {}", c.kind.label()), dim()),
                    ]))
                })
                .collect();
            let list = List::new(items)
                .block(block)
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
                .highlight_symbol("▶ ");
            f.render_stateful_widget(list, left, &mut self.changes_state);
        }
        let title = match self
            .changes_state
            .selected()
            .and_then(|i| self.changes.get(i))
        {
            Some(c) => format!(" Diferencias: {} ", c.path),
            None => " Diferencias ".to_owned(),
        };
        let lines = if self.change_lines.is_empty() {
            vec![Line::styled(
                "Pulsa g para guardar todo esto como un punto nuevo.",
                dim(),
            )]
        } else {
            self.change_lines.clone()
        };
        f.render_widget(
            Paragraph::new(lines)
                .block(Block::bordered().title(title))
                .scroll((self.scroll, 0)),
            right,
        );
    }

    fn draw_history(&mut self, f: &mut Frame, left: Rect, right: Rect) {
        let total = self.timeline.len();
        let block = Block::bordered().title(" Historial (más nuevo arriba) ");
        if total == 0 {
            f.render_widget(
                Paragraph::new("Aún no hay puntos.\nPulsa g en Cambios para guardar el primero.")
                    .block(block)
                    .wrap(Wrap { trim: false }),
                left,
            );
        } else {
            let cur = self.cur;
            let items: Vec<ListItem<'static>> = self
                .timeline
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let (mark, style) = if Some(i) == cur {
                        ("●", bold(Color::Green))
                    } else if cur.is_some_and(|c| i < c) {
                        ("◌", dim())
                    } else {
                        ("○", Style::new())
                    };
                    let mut spans = vec![
                        Span::styled(format!("{mark} #{:<3}", total - i), style),
                        Span::styled(
                            format!(" {} ", short::<H>(&p.id)),
                            Style::new().fg(Color::Yellow),
                        ),
                        Span::styled(title_of(&p.commit.message).to_owned(), style),
                    ];
                    if Some(i) == cur {
                        spans.push(Span::styled("  ← estás aquí", Style::new().fg(Color::Cyan)));
                    }
                    ListItem::new(Line::from(spans))
                })
                .collect();
            let list = List::new(items)
                .block(block)
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
                .highlight_symbol("▶ ");
            f.render_stateful_widget(list, left, &mut self.history_state);
        }
        let (title, lines) = if self.detail_mode {
            (" Detalle (git show) ", self.detail_full.clone())
        } else {
            (" Resumen (git log) ", self.detail_summary.clone())
        };
        f.render_widget(
            Paragraph::new(lines)
                .block(Block::bordered().title(title))
                .scroll((self.scroll, 0)),
            right,
        );
    }

    fn draw_footer(&self, f: &mut Frame, area: Rect) {
        let status = match &self.status {
            Some((m, true)) => Line::styled(format!(" ✗ {m}"), bold(Color::Red)),
            Some((m, false)) => Line::styled(format!(" ✓ {m}"), bold(Color::Green)),
            None => Line::raw(""),
        };
        let keys = match self.tab {
            Tab::Changes => {
                " ↑↓ elegir · g guardar punto · d descartar · [ ] atrás/adelante · ←→ pestaña · PgUp/PgDn scroll · ? ayuda · q salir"
            }
            Tab::History => {
                " ↑↓ elegir · Enter ir a ese punto · v resumen/detalle · [ ] atrás/adelante · g guardar · ←→ pestaña · ? ayuda · q salir"
            }
        };
        f.render_widget(
            Paragraph::new(vec![status, Line::styled(keys, dim())]),
            area,
        );
    }
}

fn centered(area: Rect, pw: u16, ph: u16) -> Rect {
    let w = area.width * pw / 100;
    let h = area.height * ph / 100;
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn draw_plan(f: &mut Frame, area: Rect, p: &PlanModal) {
    let r = centered(area, 94, 92);
    f.render_widget(Clear, r);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(Color::Cyan))
        .title(format!(" {} ", p.title));
    let inner = block.inner(r);
    f.render_widget(block, r);
    let is_commit = matches!(p.action, Action::Commit);
    let [main, inputs, hint] = Layout::vertical([
        Constraint::Min(5),
        Constraint::Length(if is_commit { 6 } else { 0 }),
        Constraint::Length(1),
    ])
    .areas(inner);
    let [lc, rc] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(main);

    let mut left = vec![heading("Qué hace", Color::Cyan)];
    left.extend(p.what.iter().map(|w| Line::raw(format!("• {w}"))));
    left.push(Line::raw(""));
    left.push(heading("Equivale en Git", Color::Cyan));
    left.extend(
        p.git
            .lines()
            .map(|l| Line::styled(format!("  $ {l}"), Style::new().fg(Color::Yellow))),
    );
    if !p.warns.is_empty() {
        left.push(Line::raw(""));
        left.push(heading("⚠ Atención", Color::Red));
        left.extend(
            p.warns
                .iter()
                .map(|w| Line::styled(format!("• {w}"), Style::new().fg(Color::Red))),
        );
    }
    f.render_widget(
        Paragraph::new(left)
            .block(Block::bordered().title(" Explicación "))
            .wrap(Wrap { trim: false }),
        lc,
    );

    let mut right = vec![heading("Antes", Color::Yellow)];
    right.extend(p.before.iter().cloned());
    right.push(Line::raw(""));
    right.push(heading("Después", Color::Green));
    right.extend(p.after.iter().cloned());
    right.push(Line::raw(""));
    right.push(heading("Archivos afectados", Color::Cyan));
    right.extend(p.files.iter().cloned());
    f.render_widget(
        Paragraph::new(right)
            .block(Block::bordered().title(" Antes / Después "))
            .wrap(Wrap { trim: false })
            .scroll((p.scroll, 0)),
        rc,
    );

    if is_commit {
        let [a, b] = Layout::vertical([Constraint::Length(3), Constraint::Length(3)]).areas(inputs);
        let field = |title: &'static str, text: &str, active: bool| {
            let mut t = text.to_owned();
            if active {
                t.push('▏');
            }
            let border = if active {
                Style::new().fg(Color::Yellow)
            } else {
                dim()
            };
            Paragraph::new(t).block(Block::bordered().title(title).border_style(border))
        };
        f.render_widget(
            field(" Título (obligatorio) ", &p.input_title, p.field == 0),
            a,
        );
        f.render_widget(
            field(" Descripción (opcional) ", &p.input_desc, p.field == 1),
            b,
        );
    }

    let line = match &p.error {
        Some(e) => Line::styled(format!(" ✗ {e}"), bold(Color::Red)),
        None if is_commit => Line::styled(
            " Enter guardar · Tab cambiar campo · PgUp/PgDn scroll · Esc cancelar",
            dim(),
        ),
        None if p.need_y => Line::styled(
            " y confirmar (hay cambios que se perderán) · PgUp/PgDn scroll · Esc cancelar",
            bold(Color::Red),
        ),
        None => Line::styled(" Enter confirmar · PgUp/PgDn scroll · Esc cancelar", dim()),
    };
    f.render_widget(Paragraph::new(line), hint);
}

fn draw_help(f: &mut Frame, area: Rect) {
    let r = centered(area, 86, 90);
    f.render_widget(Clear, r);
    let t = |s: &str| Line::raw(s.to_owned());
    let lines = vec![
        heading("Cómo piensa Gust", Color::Cyan),
        t("• Una sola línea de tiempo. Cada punto es una foto completa del proyecto."),
        t("• No hay staging, commit ni log por separado: guardas, avanzas o retrocedes."),
        t("• Antes de cada acción verás qué hace, su equivalente en Git y cómo queda el repo."),
        Line::raw(""),
        heading("Gust  ↔  Git", Color::Cyan),
        t("Guardar punto ........ git add -A  +  git commit"),
        t("Historial (Resumen) .. git log --oneline"),
        t("Historial (Detalle) .. git show <punto>"),
        t("Retroceder / Avanzar . git reset --hard <punto>"),
        t("Descartar cambios .... git restore .  +  git clean -fd"),
        t("Punta ................ último punto de la línea; lo que hay «adelante» de donde estás"),
        Line::raw(""),
        heading("Teclas", Color::Cyan),
        t("←/→ o Tab ..... cambiar entre Cambios e Historial"),
        t("↑/↓ ........... elegir archivo o punto        PgUp/PgDn ... desplazar el panel derecho"),
        t("Enter ......... Cambios: guardar · Historial: ir a ese punto"),
        t("g ............. guardar punto                  d ........... descartar cambios"),
        t("[ / ] ......... retroceder / avanzar un punto  v ........... Resumen ↔ Detalle"),
        t("r ............. recargar                       q ........... salir"),
        Line::raw(""),
        Line::styled("Esc, Enter o ? para cerrar", dim()),
    ];
    f.render_widget(
        Paragraph::new(lines)
            .block(
                Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(Color::Cyan))
                    .title(" Ayuda "),
            )
            .wrap(Wrap { trim: false }),
        r,
    );
}
