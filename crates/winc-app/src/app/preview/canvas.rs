//! Native JSON Canvas preview state, commands and local file cards.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, mpsc};

use cpui_render::Rect;
use winc_core::{Lines, Selection};
use winc_editor::{DocumentId, PreviewKind, PreviewMode};
use winc_preview::canvas::{Canvas, Content, Edit, MAX_BYTES, Side};
use winc_preview::{image, markdown};
use winc_theme::Palette;
use winc_typeset::Item;

use crate::app::{App, Focus, PromptKind, UserEvent};
use crate::field::TextField;
use winit::event::{MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, NamedKey};
use winit::window::CursorIcon;

type Point = (f32, f32);
const MIN_ZOOM: f32 = 0.02;
const MAX_ZOOM: f32 = 4.0;
const MAX_CARD_TEXT: usize = 24 * 1024;
const MAX_ASSETS: usize = 48;
const BORDER_HIT: f32 = 6.;
const PORT_HIT: f32 = 9.;
const SIDES: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

#[derive(Clone, Copy)]
struct Resize(i8, i8);

impl Resize {
    fn at(r: Rect, (x, y): Point) -> Option<Self> {
        if !r.inset(-BORDER_HIT, -BORDER_HIT).contains(x, y) {
            return None;
        }
        let axis = |p: f32, a: f32, b: f32| {
            let (first, last) = ((p - a).abs(), (p - b).abs());
            if first.min(last) > BORDER_HIT {
                0
            } else if first < last {
                -1
            } else {
                1
            }
        };
        let (h, v) = (axis(x, r.x, r.right()), axis(y, r.y, r.bottom()));
        (h != 0 || v != 0).then_some(Self(h, v))
    }

    fn bounds(self, mut rect: [f32; 4], dx: f32, dy: f32) -> [f32; 4] {
        for (axis, (dir, delta, min)) in [(self.0, dx, 48.), (self.1, dy, 36.)]
            .into_iter()
            .enumerate()
        {
            if dir != 0 {
                let size = rect[axis + 2];
                let next = (size + f32::from(dir) * delta).max(size.min(min));
                if dir < 0 {
                    rect[axis] += size - next;
                }
                rect[axis + 2] = next;
            }
        }
        rect
    }

    fn cursor(self) -> CursorIcon {
        match (self.0, self.1) {
            (0, _) => CursorIcon::NsResize,
            (_, 0) => CursorIcon::EwResize,
            (a, b) if a == b => CursorIcon::NwseResize,
            _ => CursorIcon::NeswResize,
        }
    }
}

pub(crate) fn anchor(rect: Rect, side: Side) -> (Point, Point) {
    let center = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
    match side {
        Side::Top => ((center.0, rect.y), (0., -1.)),
        Side::Right => ((rect.right(), center.1), (1., 0.)),
        Side::Bottom => ((center.0, rect.bottom()), (0., 1.)),
        Side::Left => ((rect.x, center.1), (-1., 0.)),
    }
}

fn port(rect: Rect, at: Point) -> Option<Side> {
    if rect.w.min(rect.h) < 2. * PORT_HIT {
        return None;
    }
    SIDES.into_iter().find(|&side| {
        let (p, _) = anchor(rect, side);
        (p.0 - at.0).hypot(p.1 - at.1) <= PORT_HIT
    })
}

fn border_side(rect: Rect, at: Point) -> Option<Side> {
    port(rect, at).or_else(|| Resize::at(rect, at).map(|_| side(rect, at)))
}

#[derive(Clone)]
pub(crate) struct Wire {
    pub id: String,
    pub side: Side,
    pub at: Point,
    pub target: Option<(String, Side)>,
}

pub(crate) struct Inline {
    pub id: String,
    doc: DocumentId,
    revision: u64,
    original: String,
    pub(in crate::app) started: std::time::Instant,
    pub field: TextField,
    pub hit: Rect,
    pub initial_click: Option<Point>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewCard {
    Text,
    File,
    Link,
    Group,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardPrompt {
    New(NewCard),
    Existing(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Fit,
    ZoomIn,
    ZoomOut,
    Add(NewCard),
    Link,
    Edit,
    Open,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Node(String),
    Edge(String),
}

#[derive(Clone)]
enum Drag {
    Wire(Wire),
    Text,
    Pan(MouseButton, Point, Point),
    Card {
        id: String,
        start: Point,
        rect: [f32; 4],
        updated: [f32; 4],
        resize: Option<Resize>,
    },
}

pub(crate) enum Material {
    Note(markdown::Markdown),
    Image(image::Pixels),
    File,
}

pub(crate) struct Asset {
    pub path: PathBuf,
    pub material: Material,
}

struct Pending {
    name: String,
    receiver: mpsc::Receiver<Option<Asset>>,
}

pub(crate) struct ProseLayout {
    pub key: (f32, f32, f32),
    pub palette: Arc<Palette>,
    pub height: f32,
    pub items: Vec<Item>,
}

#[derive(Default)]
pub(crate) struct CardScroll {
    pub offset: f32,
    pub limit: f32,
    pub hit: Rect,
}

pub(crate) struct View {
    pub doc: Option<DocumentId>,
    pub revision: u64,
    pub result: Option<Result<Arc<Canvas>, String>>,
    pub area: Rect,
    pub origin: Point,
    tool_height: f32,
    pub zoom: f32,
    pub fit_needed: bool,
    pub picked: Option<Pick>,
    pub link_from: Option<String>,
    pub buttons: Vec<(Rect, Action)>,
    pub cards: Vec<(Rect, String)>,
    pub edges: Vec<(Vec<Point>, String)>,
    pub clip: Rect,
    pub inline: Option<Inline>,
    pub text: HashMap<String, markdown::Markdown>,
    pub prose: HashMap<String, ProseLayout>,
    pub scroll: HashMap<String, CardScroll>,
    pub assets: HashMap<String, Option<Asset>>,
    pending: Option<Pending>,
    path: Option<PathBuf>,
    workspace: Option<PathBuf>,
    drag: Option<Drag>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            doc: None,
            revision: 0,
            result: None,
            area: Rect::default(),
            origin: (0., 0.),
            tool_height: 40.,
            zoom: 1.,
            fit_needed: true,
            picked: None,
            link_from: None,
            buttons: Vec::new(),
            cards: Vec::new(),
            edges: Vec::new(),
            clip: Rect::default(),
            inline: None,
            text: HashMap::new(),
            prose: HashMap::new(),
            scroll: HashMap::new(),
            assets: HashMap::new(),
            pending: None,
            path: None,
            workspace: None,
            drag: None,
        }
    }
}

impl View {
    pub fn forget(&mut self, id: DocumentId) {
        if self.doc == Some(id) {
            *self = Self::default();
        }
    }

    pub(crate) fn canvas(&self) -> Option<&Canvas> {
        self.result.as_ref()?.as_ref().ok().map(Arc::as_ref)
    }

    pub(crate) fn rect(&self, id: &str, rect: [f32; 4]) -> Rect {
        let [x, y, w, h] = match &self.drag {
            Some(Drag::Card {
                id: moving,
                updated,
                ..
            }) if moving == id => *updated,
            _ => rect,
        };
        Rect::new(
            self.area.x + self.origin.0 + x * self.zoom,
            self.area.y + self.origin.1 + y * self.zoom,
            w * self.zoom,
            h * self.zoom,
        )
    }

    pub(crate) fn wire(&self) -> Option<&Wire> {
        match &self.drag {
            Some(Drag::Wire(wire)) => Some(wire),
            _ => None,
        }
    }

    fn card_at(&self, at: Point) -> Option<(Rect, &str)> {
        if !self.clip.contains(at.0, at.1) {
            return None;
        }
        self.cards.iter().rev().find_map(|(rect, id)| {
            (port(*rect, at).is_some() || rect.inset(-BORDER_HIT, -BORDER_HIT).contains(at.0, at.1))
                .then_some((*rect, id.as_str()))
        })
    }

    fn wire_target(&self, from: &str, at: Point) -> Option<(String, Side)> {
        let (rect, id) = self.card_at(at)?;
        if id == from {
            return None;
        }
        border_side(rect, at).map(|side| (id.to_owned(), side))
    }

    pub(crate) fn fit(&mut self) {
        self.fit_needed = false;
        let Some(canvas) = self.canvas().filter(|c| !c.nodes.is_empty()) else {
            self.origin = (self.area.w / 2.0, self.area.h / 2.0);
            self.zoom = 1.0;
            return;
        };
        let mut bounds = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for node in &canvas.nodes {
            let [x, y, w, h] = node.rect;
            bounds = [
                bounds[0].min(x),
                bounds[1].min(y),
                bounds[2].max(x + w),
                bounds[3].max(y + h),
            ];
        }
        let [x, y, r, b] = bounds;
        let (w, h) = (self.area.w, (self.area.h - self.tool_height).max(1.0));
        self.zoom = ((w - 48.).max(1.) / (r - x).max(1.))
            .min((h - 48.).max(1.) / (b - y).max(1.))
            .clamp(MIN_ZOOM, 1.);
        self.origin = (
            w / 2.0 - (x + r) / 2.0 * self.zoom,
            self.tool_height + h / 2.0 - (y + b) / 2.0 * self.zoom,
        );
    }

    fn zoom_at(&mut self, point: Point, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let next = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let ratio = next / self.zoom;
        let (x, y) = (point.0 - self.area.x, point.1 - self.area.y);
        self.origin = (
            x + (self.origin.0 - x) * ratio,
            y + (self.origin.1 - y) * ratio,
        );
        self.zoom = next;
    }

    fn world(&self, point: Point) -> Point {
        (
            (point.0 - self.area.x - self.origin.0) / self.zoom,
            (point.1 - self.area.y - self.origin.1) / self.zoom,
        )
    }

    pub fn poll(&mut self) -> bool {
        let Some(job) = self.pending.take() else {
            return false;
        };
        match job.receiver.try_recv() {
            Ok(asset) => {
                self.assets.insert(job.name, asset);
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.assets.insert(job.name, None);
                true
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.pending = Some(job);
                false
            }
        }
    }
}

pub(crate) fn markdown_card(text: &str) -> markdown::Markdown {
    let limit = text.floor_char_boundary(text.len().min(MAX_CARD_TEXT));
    markdown::parse(&text[..limit])
}

/// Keep file references inside the vault, a project, or the Canvas folder.
fn local_asset(
    canvas: &Path,
    workspace: Option<&Path>,
    name: &str,
    resolve_moved: bool,
) -> Option<PathBuf> {
    let rel = Path::new(name);
    if rel.file_name().is_none()
        || rel.components().take(65).count() > 64
        || rel
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let parent = canvas.parent()?.canonicalize().ok()?;
    let vault = parent.ancestors().find(|p| p.join(".obsidian").is_dir());
    let project = parent
        .ancestors()
        .find(|p| p.join(".git").exists() || p.join(".jj").is_dir());
    // Opening a standalone file can set its own folder as the workspace.
    let workspace = workspace
        .and_then(|p| p.canonicalize().ok())
        .filter(|p| parent.starts_with(p) && p != &parent)
        .filter(|p| project.is_none_or(|project| p.starts_with(project)));
    let root = vault
        .or(workspace.as_deref())
        .or(project)
        .unwrap_or(&parent);
    let bases: Vec<_> = if vault.is_some() {
        vec![root]
    } else {
        parent
            .ancestors()
            .take_while(|base| base.starts_with(root))
            .collect()
    };
    let lookup = |base: &Path, relative: &Path| {
        let path = base.join(relative).canonicalize().ok()?;
        (path.starts_with(root) && path.is_file()).then_some(path)
    };
    if let Some(path) = bases.iter().find_map(|base| lookup(base, rel)) {
        return Some(path);
    }
    if !resolve_moved {
        return None;
    }
    // Try literal suffixes from each ancestor before walking a potentially large project.
    let parts: Vec<_> = rel
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect();
    for start in 1..parts.len().saturating_sub(1) {
        let suffix: PathBuf = parts[start..].iter().map(|c| c.as_os_str()).collect();
        let mut matches = bases.iter().filter_map(|base| lookup(base, &suffix));
        if let Some(path) = matches.next() {
            return matches.all(|other| other == path).then_some(path);
        }
    }
    (vault.is_some() || parts.len() >= 2)
        .then(|| find_moved_asset(root, rel))
        .flatten()
}

fn find_moved_asset(root: &Path, wanted: &Path) -> Option<PathBuf> {
    // A moved folder may change the prefix while preserving a uniquely identifiable suffix.
    let needed = wanted.components().count().min(2);
    let mut visited = 0;
    let mut pending = vec![(root.to_path_buf(), 0)];
    let mut best = (0, None);
    while let Some((dir, depth)) = pending.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            visited += 1;
            if visited > 25_000 {
                return None;
            }
            let ty = entry.file_type().ok();
            let path = entry.path();
            if ty.is_some_and(|ty| ty.is_dir()) {
                if depth < 32 && !entry.file_name().to_string_lossy().starts_with('.') {
                    pending.push((path, depth + 1));
                }
            } else if ty.is_some_and(|ty| ty.is_file()) && wanted.file_name() == path.file_name() {
                let score = path
                    .strip_prefix(root)
                    .ok()?
                    .components()
                    .rev()
                    .zip(wanted.components().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                if score > best.0 {
                    best = (score, Some(path));
                } else if score == best.0 {
                    best.1 = None;
                }
            }
        }
    }
    let path = best.1.filter(|_| best.0 >= needed)?.canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

fn asset(canvas: &Path, workspace: Option<&Path>, name: &str) -> Option<Asset> {
    let (file, subpath) = name
        .split_once('\n')
        .map_or((name, None), |(file, sub)| (file, Some(sub)));
    let path = local_asset(canvas, workspace, file, true)?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let material = if ext.eq_ignore_ascii_case("md") {
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .ok()?
            .take(512 * 1024)
            .read_to_end(&mut bytes)
            .ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let text = subpath
            .and_then(|sub| note_section(&text, sub))
            .unwrap_or(&text);
        Material::Note(markdown_card(text))
    } else if image::is_image(&path) || image::is_svg(&path) {
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .ok()?
            .take(16 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > 16 * 1024 * 1024 {
            return None;
        }
        if ext.eq_ignore_ascii_case("svg") {
            let drawing =
                winc_preview::svg::Drawing::parse_icon(std::str::from_utf8(&bytes).ok()?).ok()?;
            let scale = (768.0 / drawing.width.max(drawing.height).max(1.0)).min(1.0);
            Material::Image(drawing.render(
                (drawing.width * scale).round().max(1.) as u32,
                (drawing.height * scale).round().max(1.) as u32,
            ))
        } else {
            let picture = image::load_bytes_within(&bytes, 12_000_000).ok()?;
            let scale = (768.0 / picture.width.max(picture.height).max(1) as f32).min(1.0);
            Material::Image(picture.render(
                (picture.width as f32 * scale).round().max(1.) as u32,
                (picture.height as f32 * scale).round().max(1.) as u32,
            ))
        }
    } else {
        Material::File
    };
    Some(Asset { path, material })
}

fn note_section<'a>(text: &'a str, subpath: &str) -> Option<&'a str> {
    let needle = subpath.strip_prefix('#')?;
    if let Some(block) = needle.strip_prefix('^') {
        let mut end = 0;
        for line in text.split_inclusive('\n') {
            let from = end;
            end += line.len();
            if line
                .trim_end()
                .strip_suffix(block)
                .is_some_and(|part| part.ends_with(" ^"))
            {
                return Some(&text[from..end]);
            }
        }
        return None;
    }
    let mut offset = 0;
    let mut start = None;
    for line in text.split_inclusive('\n') {
        let name = line.trim_start_matches('#');
        let level = line.len() - name.len();
        if (1..=6).contains(&level) && name.starts_with(' ') {
            if let Some((from, depth)) = start {
                if level <= depth {
                    return Some(&text[from..offset]);
                }
            } else if name.trim().eq_ignore_ascii_case(needle) {
                start = Some((offset, level));
            }
        }
        offset += line.len();
    }
    start.map(|(from, _)| &text[from..])
}

pub(crate) fn asset_key(file: &str, subpath: Option<&str>) -> String {
    match subpath {
        Some(sub) => format!("{file}\n{sub}"),
        None => file.into(),
    }
}

fn new_id(canvas: &Canvas) -> String {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    (seed..)
        .map(|n| format!("{n:016x}"))
        .find(|id| {
            !canvas.nodes.iter().any(|node| node.id == *id)
                && !canvas.edges.iter().any(|edge| edge.id == *id)
        })
        .expect("Canvas IDs cannot exhaust the namespace")
}

fn side(rect: Rect, point: Point) -> Side {
    let x = point.0 - rect.x;
    let y = point.1 - rect.y;
    let distances = [
        (y.abs(), Side::Top),
        ((rect.w - x).abs(), Side::Right),
        ((rect.h - y).abs(), Side::Bottom),
        (x.abs(), Side::Left),
    ];
    distances
        .into_iter()
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
        .1
}

fn line_distance_squared(p: Point, a: Point, b: Point) -> f32 {
    let d = (b.0 - a.0, b.1 - a.1);
    let v = (p.0 - a.0, p.1 - a.1);
    let t = ((v.0 * d.0 + v.1 * d.1) / (d.0 * d.0 + d.1 * d.1).max(f32::EPSILON)).clamp(0., 1.);
    (v.0 - t * d.0).powi(2) + (v.1 - t * d.1).powi(2)
}

fn unescape_card(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            let escape = match chars.peek() {
                Some('n') => Some('\n'),
                Some('r') => Some('\r'),
                Some('\\') => Some('\\'),
                _ => None,
            };
            if let Some(value) = escape {
                chars.next();
                out.push(value);
                continue;
            }
        }
        out.push(ch);
    }
    out
}

impl App {
    pub(crate) fn prepare_canvas(&mut self, area: Rect, tool_height: f32) {
        self.refresh_canvas(area, tool_height);
        let view = &mut self.preview.canvas;
        view.buttons.clear();
        view.cards.clear();
        view.edges.clear();
        for scroll in view.scroll.values_mut() {
            scroll.hit = Rect::default();
        }
        if let Some(inline) = &mut view.inline {
            inline.hit = Rect::default();
        }
    }

    fn refresh_canvas(&mut self, area: Rect, tool_height: f32) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let view = &mut self.preview.canvas;
        if view.doc != Some(doc.id) {
            *view = View {
                doc: Some(doc.id),
                path: doc.path.clone(),
                ..View::default()
            };
        }
        let workspace = self.editor.workspace.as_ref().map(|w| &w.root);
        if view.path != doc.path || view.workspace.as_ref() != workspace {
            view.workspace = workspace.cloned();
            view.path.clone_from(&doc.path);
            view.assets.clear();
            view.prose.clear();
            view.scroll.clear();
            view.pending = None;
        }
        view.area = area;
        view.tool_height = tool_height;
        if view.result.is_none() || view.revision != doc.revision {
            let result = doc
                .text()
                .rope()
                .filter(|rope| rope.len_bytes() <= MAX_BYTES)
                .ok_or_else(|| "Canvas exceeds the preview size limit".to_owned())
                .and_then(|rope| {
                    let text = rope.to_string();
                    Canvas::parse(if text.trim().is_empty() { "{}" } else { &text })
                });
            view.revision = doc.revision;
            view.drag = None;
            view.link_from = None;
            if !view.scroll.is_empty() {
                if let (Some(old), Ok(new)) = (
                    view.result.as_ref().and_then(|result| result.as_ref().ok()),
                    &result,
                ) {
                    let contents: HashMap<_, _> = old
                        .nodes
                        .iter()
                        .map(|node| (node.id.as_str(), &node.content))
                        .collect();
                    let retained: std::collections::HashSet<_> = new
                        .nodes
                        .iter()
                        .filter(|node| contents.get(node.id.as_str()) == Some(&&node.content))
                        .map(|node| node.id.as_str())
                        .collect();
                    view.scroll.retain(|id, _| retained.contains(id.as_str()));
                } else {
                    view.scroll.clear();
                }
            }
            view.result = Some(result.map(Arc::new));
            view.text.clear();
            view.prose.clear();
            if let Some(canvas) = view.canvas() {
                let keep = match view.picked.as_ref() {
                    Some(Pick::Node(id)) => canvas.nodes.iter().any(|n| &n.id == id),
                    Some(Pick::Edge(id)) => canvas.edges.iter().any(|e| &e.id == id),
                    None => true,
                };
                if !keep {
                    view.picked = None;
                }
            }
        }
        if view.fit_needed {
            view.fit();
        }
        view.poll();
        view.clip = Rect::new(
            area.x,
            area.y + tool_height,
            area.w,
            (area.h - tool_height).max(0.),
        );
    }

    pub(crate) fn load_canvas_asset(&mut self, name: &str) {
        let view = &mut self.preview.canvas;
        let Some(path) = view.path.clone().filter(|p| !winc_backend::is_remote(p)) else {
            return;
        };
        if view.pending.is_some()
            || view.assets.contains_key(name)
            || view.assets.len() >= MAX_ASSETS
        {
            return;
        }
        let workspace = view.workspace.clone();
        let key = name.to_owned();
        let file = key.split_once('\n').map_or(key.as_str(), |(path, _)| path);
        if file.is_empty() {
            return;
        }
        let Some(proxy) = self.link.proxy.clone() else {
            view.assets
                .insert(key.clone(), asset(&path, workspace.as_deref(), &key));
            return;
        };
        let (tx, rx) = mpsc::channel();
        view.pending = Some(Pending {
            name: key.clone(),
            receiver: rx,
        });
        winc_editor::background::spawn_blocking(move || {
            let _ = tx.send(asset(&path, workspace.as_deref(), &key));
            let _ = proxy.send_event(UserEvent::ImageReady);
        });
    }

    fn canvas_active_at(&self, at: Point) -> bool {
        self.preview.canvas.area.contains(at.0, at.1)
            && !self.overlay_covers(at.0, at.1)
            && !self.panel_covers(at.0, at.1)
            && self.editor.active().is_some_and(|doc| {
                Some(doc.id) == self.preview.canvas.doc
                    && doc.preview_kind() == Some(PreviewKind::Canvas)
                    && doc.preview_mode() != PreviewMode::Source
                    && (doc.preview_mode() != PreviewMode::Split
                        || self.layout.split.contains(at.0, at.1))
                    && (doc.preview_mode() != PreviewMode::Preview
                        || self.layout.editor.contains(at.0, at.1))
            })
    }

    pub(crate) fn json_canvas_edge_hover_at(&self, at: Point) -> Option<(Rect, &str, Side)> {
        if !self.canvas_active_at(at) {
            return None;
        }
        let (rect, id) = self.preview.canvas.card_at(at)?;
        if rect.w.min(rect.h) < 2. * PORT_HIT
            || self
                .preview
                .canvas
                .inline
                .as_ref()
                .is_some_and(|inline| inline.id == id)
        {
            return None;
        }
        Some((rect, id, border_side(rect, at)?))
    }

    pub(crate) fn press_json_canvas(&mut self, button: MouseButton) -> bool {
        if !matches!(button, MouseButton::Left | MouseButton::Middle) {
            return false;
        }
        let at = self.mouse_position();
        if !self.canvas_active_at(at) {
            return false;
        }
        let clicks = if button == MouseButton::Left {
            self.click_count(at.0, at.1)
        } else {
            1
        };
        if button == MouseButton::Left && self.json_canvas_text_at(at) {
            let shift = self.pointer.modifiers.shift_key();
            let view = &mut self.preview.canvas;
            if let Some(inline) = &mut view.inline {
                let pos = inline.field.view.position_at_point(at.0, at.1);
                if clicks == 2 && !shift {
                    inline.field.select_word_at(pos);
                } else {
                    inline.field.set_caret(pos, shift);
                    view.drag = Some(Drag::Text);
                }
            }
            self.reset_blink();
            self.request_redraw();
            return true;
        }
        let show_port = self.json_canvas_edge_hover_at(at).is_some();
        self.set_focus(Focus::Editor);
        let editable = self
            .editor
            .active()
            .is_some_and(|d| d.readonly_reason().is_none());
        let view = &mut self.preview.canvas;
        view.drag = None;
        if button == MouseButton::Middle {
            view.drag = Some(Drag::Pan(button, at, view.origin));
            return true;
        }
        if let Some((_, action)) = view
            .buttons
            .iter()
            .find(|(rect, _)| rect.contains(at.0, at.1))
            .copied()
        {
            self.canvas_action(action);
            return true;
        }
        let hit = view.card_at(at).map(|(rect, id)| (rect, id.to_owned()));
        let on_border = editable
            && hit.as_ref().is_some_and(|(rect, _)| {
                (show_port && port(*rect, at).is_some()) || Resize::at(*rect, at).is_some()
            });
        let edge = view.edges.iter().rev().find(|(points, _)| {
            points
                .windows(2)
                .any(|p| line_distance_squared(at, p[0], p[1]) <= 36.0)
        });
        let hit_is_group = hit.as_ref().is_some_and(|(_, id)| {
            view.canvas().is_some_and(|c| {
                c.nodes
                    .iter()
                    .any(|n| &n.id == id && matches!(n.content, Content::Group(_)))
            })
        });
        if let Some((_, edge_id)) = edge
            && (hit.is_none() || hit_is_group)
            && view.link_from.is_none()
            && !on_border
        {
            view.picked = Some(Pick::Edge(edge_id.clone()));
            self.request_redraw();
            return true;
        }
        if let Some((bounds, id)) = hit {
            if let Some(from) = view.link_from.take()
                && from != id
                && editable
            {
                let Some(canvas) = view.canvas() else {
                    return true;
                };
                let Some(node) = canvas.nodes.iter().find(|n| n.id == from) else {
                    return true;
                };
                let source = view.rect(&node.id, node.rect);
                let target_side = side(bounds, at);
                let source_side =
                    side(source, (bounds.x + bounds.w / 2., bounds.y + bounds.h / 2.));
                let edge = new_id(canvas);
                if self.canvas_edit(Edit::AddEdge(
                    &edge,
                    (&from, source_side),
                    (&id, target_side),
                )) {
                    self.preview.canvas.picked = Some(Pick::Edge(edge));
                }
                return true;
            }
            view.picked = Some(Pick::Node(id.clone()));
            if editable
                && show_port
                && let Some(side) = port(bounds, at)
            {
                view.drag = Some(Drag::Wire(Wire {
                    id,
                    side,
                    at,
                    target: None,
                }));
                self.update_cursor_icon();
                self.request_redraw();
                return true;
            }
            let resize = editable.then(|| Resize::at(bounds, at)).flatten();
            if clicks == 2 && resize.is_none() {
                let action = if view
                    .canvas()
                    .and_then(|c| c.nodes.iter().find(|n| n.id == id))
                    .is_some_and(|node| {
                        matches!(node.content, Content::File(..) | Content::Link(_))
                    }) {
                    Action::Open
                } else {
                    Action::Edit
                };
                if action == Action::Edit && self.start_canvas_text(&id, Some(at)) {
                    return true;
                }
                self.canvas_action(action);
            } else if editable
                && let Some(rect) = view
                    .canvas()
                    .and_then(|c| c.nodes.iter().find(|n| n.id == id))
                    .map(|n| n.rect)
            {
                view.drag = Some(Drag::Card {
                    id,
                    start: at,
                    rect,
                    updated: rect,
                    resize,
                });
            }
        } else {
            view.link_from = None;
            view.picked = None;
            view.drag = Some(Drag::Pan(button, at, view.origin));
        }
        self.request_redraw();
        true
    }

    pub(crate) fn move_json_canvas(&mut self, x: f32, y: f32) -> bool {
        let view = &mut self.preview.canvas;
        let target = view
            .wire()
            .and_then(|wire| view.wire_target(&wire.id, (x, y)));
        match view.drag.as_mut() {
            Some(Drag::Wire(wire)) => {
                wire.at = (x, y);
                wire.target = target;
            }
            Some(Drag::Text) => {
                if let Some(inline) = &mut view.inline {
                    let pos = inline.field.view.position_at_point(x, y);
                    inline.field.set_caret(pos, true);
                }
            }
            Some(Drag::Pan(_, start, origin)) => {
                view.origin = (origin.0 + x - start.0, origin.1 + y - start.1)
            }
            Some(Drag::Card {
                start,
                rect,
                updated,
                resize,
                ..
            }) => {
                let (dx, dy) = ((x - start.0) / view.zoom, (y - start.1) / view.zoom);
                *updated = *rect;
                if let Some(resize) = resize {
                    *updated = resize.bounds(*rect, dx, dy);
                } else {
                    updated[0] += dx;
                    updated[1] += dy;
                }
            }
            None => return false,
        }
        self.request_redraw();
        true
    }

    pub(crate) fn release_json_canvas(&mut self, button: MouseButton) -> bool {
        let at = self.mouse_position();
        let on_board = self.canvas_active_at(at);
        let view = &mut self.preview.canvas;
        match view.drag.as_ref() {
            Some(Drag::Pan(key, ..)) if *key == button => (),
            Some(Drag::Card { .. } | Drag::Wire(_) | Drag::Text) if button == MouseButton::Left => {
                ()
            }
            _ => return false,
        };
        match view.drag.take() {
            Some(Drag::Card {
                id, rect, updated, ..
            }) if rect.map(f32::round) != updated.map(f32::round) => {
                self.canvas_edit(Edit::Bounds(&id, updated));
            }
            Some(Drag::Wire(wire)) if on_board => {
                if let Some((id, side)) = view.wire_target(&wire.id, at)
                    && let Some(canvas) = view.canvas()
                {
                    let edge = new_id(canvas);
                    if self.canvas_edit(Edit::AddEdge(&edge, (&wire.id, wire.side), (&id, side))) {
                        self.preview.canvas.picked = Some(Pick::Edge(edge));
                    }
                }
            }
            _ => {}
        }
        self.update_cursor_icon();
        self.request_redraw();
        true
    }

    pub(crate) fn wheel_json_canvas(&mut self, delta: MouseScrollDelta, continuous: bool) -> bool {
        let at = self.mouse_position();
        if !self.canvas_active_at(at) {
            return false;
        }
        let (dx, dy) = self.wheel_distance(delta, continuous);
        let zoom = self.pointer.modifiers.control_key() || self.pointer.modifiers.super_key();
        let view = &mut self.preview.canvas;
        if !zoom
            && let Some(inline) = &mut view.inline
            && inline.hit.contains(at.0, at.1)
        {
            inline.field.wheel_scroll(-dy);
        } else if zoom {
            view.zoom_at(at, (dy / 250.0).clamp(-1.0, 1.0).exp());
        } else {
            let (mut horizontal, mut remaining) = (dx, dy);
            if dy != 0.
                && view.drag.is_none()
                && let Some(id) = view.card_at(at).map(|(_, id)| id.to_owned())
                && let Some(scroll) = view.scroll.get_mut(&id)
                && scroll.hit.contains(at.0, at.1)
            {
                let old = scroll.offset;
                let next = old - dy / view.zoom;
                scroll.offset = next.clamp(0., scroll.limit);
                if scroll.offset != old {
                    horizontal = 0.;
                    remaining = (scroll.offset - next) * view.zoom;
                }
            }
            view.origin.0 += horizontal;
            view.origin.1 += remaining;
        }
        self.request_redraw();
        true
    }

    fn canvas_action(&mut self, action: Action) {
        let view = &mut self.preview.canvas;
        let center = (
            view.area.x + view.area.w / 2.,
            view.area.y + view.area.h / 2.,
        );
        match action {
            Action::Fit => view.fit(),
            Action::ZoomIn => view.zoom_at(center, 1.25),
            Action::ZoomOut => view.zoom_at(center, 0.8),
            Action::Add(kind) => self.canvas_prompt(CardPrompt::New(kind), ""),
            Action::Link => {
                if let Some(Pick::Node(id)) = &view.picked {
                    view.link_from = Some(id.clone());
                }
            }
            Action::Delete => match view.picked.clone() {
                Some(Pick::Node(id)) => {
                    self.canvas_edit(Edit::RemoveNode(&id));
                }
                Some(Pick::Edge(id)) => {
                    self.canvas_edit(Edit::RemoveEdge(&id));
                }
                None => {}
            },
            Action::Edit | Action::Open => {
                let Some(Pick::Node(id)) = view.picked.clone() else {
                    return;
                };
                let Some(node) = view
                    .canvas()
                    .and_then(|c| c.nodes.iter().find(|n| n.id == id))
                else {
                    return;
                };
                let content = node.content.clone();
                if action == Action::Edit {
                    if self.start_canvas_text(&id, None) {
                        return;
                    }
                    let value = match &content {
                        Content::Text(s)
                        | Content::File(s, _)
                        | Content::Link(s)
                        | Content::Group(s) => s,
                        Content::Other(_) => return,
                    };
                    self.canvas_prompt(CardPrompt::Existing(id), value);
                } else {
                    match content {
                        Content::Link(url)
                            if url.starts_with("https://") || url.starts_with("http://") =>
                        {
                            self.open_link(&url)
                        }
                        Content::File(file, sub) => {
                            let key = asset_key(&file, sub.as_deref());
                            let path = view
                                .assets
                                .get(&key)
                                .and_then(Option::as_ref)
                                .map(|a| a.path.clone())
                                .or_else(|| {
                                    view.path
                                        .as_deref()
                                        .filter(|p| !winc_backend::is_remote(p))
                                        .and_then(|canvas| {
                                            local_asset(
                                                canvas,
                                                view.workspace.as_deref(),
                                                &file,
                                                false,
                                            )
                                        })
                                });
                            if let Some(path) = path {
                                self.open_path(&path);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.request_redraw();
    }

    fn start_canvas_text(&mut self, id: &str, at: Option<Point>) -> bool {
        let view = &mut self.preview.canvas;
        let Some(doc) = self
            .editor
            .active()
            .filter(|d| d.readonly_reason().is_none())
        else {
            return false;
        };
        let Some(Content::Text(text)) = view
            .canvas()
            .and_then(|c| c.nodes.iter().find(|n| n.id == id))
            .map(|n| &n.content)
        else {
            return false;
        };
        let field = TextField::multiline()
            .keeping_tabs()
            .shared(Arc::new(text.clone()), MAX_BYTES);
        view.inline = Some(Inline {
            id: id.to_owned(),
            doc: doc.id,
            revision: doc.revision,
            original: text.clone(),
            started: std::time::Instant::now(),
            field,
            hit: Rect::default(),
            initial_click: at,
        });
        self.set_focus(Focus::CanvasText);
        self.reset_blink();
        self.request_redraw();
        true
    }

    pub(crate) fn json_canvas_text_at(&self, at: Point) -> bool {
        self.focus == Focus::CanvasText
            && self.canvas_active_at(at)
            && self
                .preview
                .canvas
                .inline
                .as_ref()
                .is_some_and(|i| i.hit.contains(at.0, at.1))
    }

    pub(in crate::app) fn cancel_canvas_connection(&mut self) -> bool {
        if self.editor.active().is_none_or(|d| {
            Some(d.id) != self.preview.canvas.doc || d.preview_mode() == PreviewMode::Source
        }) {
            return false;
        }
        let view = &mut self.preview.canvas;
        let dragging = matches!(view.drag, Some(Drag::Wire(_)));
        if dragging {
            view.drag = None;
        }
        let pending = view.link_from.take().is_some();
        if dragging || pending {
            self.request_redraw();
        }
        dragging || pending
    }

    pub(in crate::app) fn canvas_text_key(&mut self, key: &Key, command: bool) -> bool {
        if !matches!(
            key,
            Key::Named(NamedKey::Enter | NamedKey::Escape | NamedKey::Tab)
        ) {
            return false;
        }
        if !self.ime.field_preedit.is_empty() {
            return true;
        }
        match key {
            Key::Named(NamedKey::Escape) => {
                self.finish_canvas_text(false);
                self.set_focus(Focus::Editor);
            }
            Key::Named(NamedKey::Enter) if command => self.set_focus(Focus::Editor),
            Key::Named(NamedKey::Enter) => self.insert_field_text("\n"),
            Key::Named(NamedKey::Tab) if !command => self.insert_field_text("\t"),
            _ => return false,
        }
        true
    }

    pub(in crate::app) fn canvas_text_valid(&self) -> bool {
        self.preview.canvas.inline.as_ref().is_some_and(|i| {
            self.editor.active().is_some_and(|d| {
                d.id == i.doc
                    && d.revision == i.revision
                    && d.readonly_reason().is_none()
                    && d.preview_mode() != PreviewMode::Source
            })
        })
    }

    pub(in crate::app) fn finish_canvas_text(&mut self, apply: bool) {
        let valid = self.canvas_text_valid();
        let view = &mut self.preview.canvas;
        let Some(inline) = view.inline.take() else {
            return;
        };
        if matches!(view.drag, Some(Drag::Text)) {
            view.drag = None;
        }
        if apply && valid && inline.field.text() != inline.original {
            self.canvas_edit(Edit::Content(&inline.id, inline.field.text()));
            // Synchronize the parsed revision before routing the click that left the field.
            let (area, height) = (self.preview.canvas.area, self.preview.canvas.tool_height);
            self.refresh_canvas(area, height);
        }
        self.request_redraw();
    }

    pub(in crate::app) fn json_canvas_cursor(&self, at: Point) -> Option<CursorIcon> {
        if self.json_canvas_text_at(at) {
            return Some(CursorIcon::Text);
        }
        if !self.canvas_active_at(at)
            || self
                .editor
                .active()
                .is_none_or(|d| d.readonly_reason().is_some())
        {
            return None;
        }
        let (rect, _) = self.preview.canvas.card_at(at)?;
        if self.json_canvas_edge_hover_at(at).is_some() && port(rect, at).is_some() {
            return Some(CursorIcon::Crosshair);
        }
        Resize::at(rect, at).map(Resize::cursor)
    }

    fn canvas_prompt(&mut self, card: CardPrompt, value: &str) {
        let Some(doc) = self
            .editor
            .active()
            .filter(|doc| doc.readonly_reason().is_none())
        else {
            return;
        };
        let mut field = TextField::default();
        field.set_text(
            &value
                .replace('\\', "\\\\")
                .replace('\n', "\\n")
                .replace('\r', "\\r"),
        );
        self.open_prompt(
            PromptKind::CanvasCard {
                doc: doc.id,
                revision: doc.revision,
                card,
            },
            field,
        );
    }

    pub(in crate::app) fn canvas_prompt_submit(
        &mut self,
        doc: DocumentId,
        revision: u64,
        card: CardPrompt,
        value: &str,
    ) {
        if !self
            .editor
            .active()
            .is_some_and(|d| (d.id, d.revision) == (doc, revision))
        {
            return;
        }
        let value = unescape_card(value);
        match card {
            CardPrompt::Existing(id) => {
                self.canvas_edit(Edit::Content(&id, &value));
            }
            CardPrompt::New(kind) => {
                let view = &self.preview.canvas;
                let Some(canvas) = view.canvas() else {
                    return;
                };
                let id = new_id(canvas);
                let (x, y) = view.world((
                    view.area.x + view.area.w / 2.,
                    view.area.y + view.area.h / 2.,
                ));
                let content = match kind {
                    NewCard::Text => Content::Text(value),
                    NewCard::File => {
                        let (file, sub) = value
                            .split_once('#')
                            .map_or((value.as_str(), None), |(f, s)| (f, Some(format!("#{s}"))));
                        Content::File(file.into(), sub)
                    }
                    NewCard::Link => Content::Link(value),
                    NewCard::Group => Content::Group(value),
                };
                if self.canvas_edit(Edit::AddNode(&id, [x - 125., y - 80., 250., 160.], content)) {
                    self.preview.canvas.picked = Some(Pick::Node(id));
                }
            }
        }
    }

    pub(in crate::app) fn canvas_edit(&mut self, edit: Edit<'_>) -> bool {
        let view = &self.preview.canvas;
        let Some(doc) = self.editor.active_mut().filter(|d| {
            Some(d.id) == view.doc && d.revision == view.revision && d.readonly_reason().is_none()
        }) else {
            return false;
        };
        let Some(canvas) = view.canvas() else {
            return false;
        };
        let text = match canvas.edited(edit) {
            Ok(text) => text,
            Err(error) => {
                self.flash(error);
                return false;
            }
        };
        let changed = doc.replace_text_range(0..doc.text().end_pos(), text, Selection::point(0));
        if changed {
            self.request_redraw();
        }
        changed
    }
}
