//! Embed mode (book_write's 지면): the editor reduced to correcting text and moving labelled
//! frames on a grid, inside a host page that it reports each edit to.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use designcraft_doc::{CellAddr, Content, Document, Item, ItemId, SpreadRef, Story, StoryId};
use designcraft_geom::Rect;
use serde_json::Value;

/// The tools an embedded editor may use: the type tool and the selection tool.
pub const TOOLS: &[&str] = &["type", "selection"];

/// Command prefixes an embedded editor refuses: formatting, styles, and anything that adds,
/// removes or rearranges objects, frames, tables, pages or threads. Text typing and deleting (text.insert, text.delete …), the
/// selection, view and file.open/close stay allowed.
pub const DENIED: &[&str] = &[
    // formatting and styles
    "type.",
    "style.",
    "swatch.",
    "strokeStyle.",
    "color.",
    "font.",
    "condition.",
    "page.",
    // adding, removing or rearranging objects, frames, tables, pages, layers and threads
    "object.",
    "frame.",
    "path.",
    "line.",
    "place.",
    "table.",
    "layer.",
    "layout.",
    "guide.",
    "flex.",
    "liquid.",
    "states.",
    "library.",
    "snippet.",
    "conveyor.",
    "data.",
    "anchor.",
    "anchored.",
    "footnote.",
    "endnote.",
    "math.",
    "xref.",
    "variables.",
    "hyperlink.",
    "xml.",
    "toc.",
    "index.",
    "book.",
    "links.",
    "script.",
    "prefs.",
    "edit.cut",
    "edit.paste",
    "edit.duplicate",
    "edit.clear",
    "edit.stepAndRepeat",
    "transform.scale",
    "transform.flip",
    "transform.shear",
    "transform.clear",
    "text.thread",
    "text.unthread",
    "text.removeFromThread",
    "text.release",
    "story.link",
    "story.unlink",
    "story.placeAndLink",
    "story.updateLink",
    "story.setDirection",
    "file.",
    "document.",
];

/// Ids allowed although their prefix is denied: opening and closing the host's document. The
/// embed's own lock, snap and undo go through Session::execute_trusted, past the filter.
pub const ALLOWED: &[&str] = &["file.openBytes", "file.close", "object.findByLabel", "story.links"];

pub fn tool_allowed(id: &str) -> bool {
    TOOLS.contains(&id)
}

pub fn command_allowed(id: &str, params: &Value) -> bool {
    if id == "object.fit" {
        return fit_allowed(params);
    }
    ALLOWED.contains(&id) || !DENIED.iter().any(|p| id.starts_with(p))
}

/// Object › Fitting moves or scales the placed graphic inside its frame, as an image frame's
/// content may move (`contentMoved`): every mode but Fit Frame to Content, which resizes the
/// frame. Locked frames (every unlabelled one) are left as they are.
fn fit_allowed(params: &Value) -> bool {
    params.get("mode").and_then(Value::as_str).unwrap_or("fitProportionally") != "fitFrameToContent"
}

/// The tools studio mode may use: selecting, panning and zooming. Nothing on the page is typed or drawn.
pub const STUDIO_TOOLS: &[&str] = &["selection", "hand", "zoom"];

/// The character attributes a studio may change in a paragraph style (exact camelCase keys).
pub const STUDIO_CHARS: &[&str] = &["fontFamily", "fontStyle", "size", "tracking", "fill"];

/// The paragraph attributes a studio may change in a paragraph style (exact camelCase keys).
pub const STUDIO_PARA: &[&str] = &["align", "leftIndent", "rightIndent", "firstLineIndent"];

/// Ids studio mode allows although [`STUDIO_REFUSED`] names them: switching between its
/// documents' tabs, and the host's own opening and closing of them (`studio_load`; the user's
/// are refused in `DesignApp::run`).
pub const STUDIO_ALLOWED: &[&str] = &["file.activate", "file.openBytes", "file.close"];

/// The edits studio mode allows although they're undoable: moving and resizing the frames (the
/// selection tool's drag, its handles, the arrows), for the `place:` items, the only ones it
/// leaves unlocked ([`Kind::Place`]). Not a copy (Alt-drag), nor the content (the content
/// grabber, or a resize that scales what's inside); the backstop (`studio_change`) undoes a move
/// of anything but a `place:` item.
pub const STUDIO_MOVES: &[&str] = &["transform.move", "transform.resize"];

/// The commands (ids, or prefixes ending in `.`) studio refuses although they leave the document's
/// undo history alone: opening, closing, creating, saving, exporting, packaging and printing
/// documents, books and libraries; the app's own state (preferences, colour settings, font
/// folders, swatch and snippet files); the ones that change a document without an undo step
/// (the conveyor, Data Merge's preview); and every text command (typing, the caret, text
/// selections).
pub const STUDIO_REFUSED: &[&str] = &[
    "file.",
    "book.",
    "app.",
    "prefs.",
    "text.",
    "library.add",
    "library.close",
    "library.new",
    "library.open",
    "library.remove",
    "color.loadProfile",
    "color.settings",
    "font.addFolder",
    "swatch.save",
    "snippet.export",
    "conveyor.clear",
    "conveyor.collect",
    "data.preview",
];

pub fn studio_tool_allowed(id: &str) -> bool {
    STUDIO_TOOLS.contains(&id)
}

/// The tools panel's groups holding only the tools `allowed` keeps, each group's flyout too; an
/// empty group is a separator, as in [`TOOL_GROUPS`](designcraft_tools::TOOL_GROUPS). Groups left
/// empty go, and so does a separator that would lead, trail or follow another.
pub fn tool_groups(allowed: impl Fn(&str) -> bool) -> Vec<Vec<designcraft_tools::ToolInfo>> {
    let mut out: Vec<Vec<designcraft_tools::ToolInfo>> = Vec::new();
    for g in designcraft_tools::TOOL_GROUPS {
        if g.is_empty() {
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(Vec::new());
            }
            continue;
        }
        let kept: Vec<_> = g.iter().copied().filter(|t| allowed(t.id)).collect();
        if !kept.is_empty() {
            out.push(kept);
        }
    }
    if out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    out
}

/// Whether the tools panel has enough buttons to fold into two columns (its chevron).
pub fn foldable(groups: &[Vec<designcraft_tools::ToolInfo>]) -> bool {
    groups.iter().filter(|g| !g.is_empty()).count() > 4
}

/// Whether `id` is one of [`STUDIO_REFUSED`]: the id itself, or under one of its prefixes.
fn studio_refused(id: &str) -> bool {
    STUDIO_REFUSED.iter().any(|r| if r.ends_with('.') { id.starts_with(r) } else { id == *r || id.starts_with(&format!("{r}.")) })
}

/// Studio mode's command filter: every engine command that leaves the undo history alone (view,
/// navigation, selection, queries such as `font.list` and the style lists, undo and redo) but
/// [`STUDIO_REFUSED`]'s, plus `style.paragraph.edit` that only changes allow-listed attributes
/// (directly, or as a live preview) and [`STUDIO_MOVES`]' frame moves. App-level ids (not engine commands) go on as in 교정/교열,
/// after `studio_ui_command_allowed`.
pub fn studio_command_allowed(id: &str, params: &Value) -> bool {
    if id == "style.paragraph.edit" {
        return studio_style_edit_allowed(params);
    }
    if STUDIO_ALLOWED.contains(&id) {
        return true;
    }
    if STUDIO_MOVES.contains(&id) {
        let on = |k: &str| params.get(k).and_then(Value::as_bool).unwrap_or(false);
        return !on("copy") && !on("content");
    }
    if studio_refused(id) {
        return false;
    }
    // A live preview runs its command: only one studio allows.
    if id == "edit.preview" {
        let command = params.get("command").and_then(Value::as_str).unwrap_or_default();
        return command != "edit.preview"
            && designcraft_engine::find_command(command).is_some()
            && studio_command_allowed(command, params.get("params").unwrap_or(&Value::Null));
    }
    match designcraft_engine::find_command(id) {
        Some(spec) => !spec.undoable,
        None => command_allowed(id, params),
    }
}

/// Studio mode without chrome (`chrome: false`, book_write's 디자인수정 that shows only the pages):
/// [`studio_command_allowed`] but nothing edits a style either — `style.paragraph.edit` is refused,
/// directly or as a live preview. The host edits the styles itself and lays the pages out again.
pub fn studio_bare_command_allowed(id: &str, params: &Value) -> bool {
    let command = if id == "edit.preview" { params.get("command").and_then(Value::as_str).unwrap_or_default() } else { id };
    command != "style.paragraph.edit" && studio_command_allowed(id, params)
}

/// `style.paragraph.edit` params holding just `name` and `chars` / `para` objects whose keys are
/// all exactly in [`STUDIO_CHARS`] / [`STUDIO_PARA`]: no rename, basedOn or nextStyle.
fn studio_style_edit_allowed(params: &Value) -> bool {
    let Some(p) = params.as_object() else { return false };
    let only = |v: &Value, keys: &[&str]| v.as_object().is_some_and(|o| o.keys().all(|k| keys.contains(&k.as_str())));
    p.get("name").is_some_and(Value::is_string)
        && p.iter().all(|(k, v)| match k.as_str() {
            "name" => true,
            "chars" => only(v, STUDIO_CHARS),
            "para" => only(v, STUDIO_PARA),
            _ => false,
        })
}

/// Each paragraph style's own stored definition (`{name, basedOn?, nextStyle?, para, chars,
/// shortcut}`), not its resolved values, by name: what the host diffs to see a style change.
pub fn paragraph_styles(doc: &Document) -> BTreeMap<String, Value> {
    doc.styles.paragraph.iter().filter_map(|st| Some((st.name.clone(), serde_json::to_value(st).ok()?))).collect()
}

/// The app-level ids (handled by the UI, never reaching the engine) an embedded editor refuses:
/// view toggles and screen modes that would bring chrome back, panels, windows, dialogs and help.
/// Zooming, fitting and going to a page or spread stay.
pub fn ui_command_allowed(id: &str) -> bool {
    if let Some(v) = id.strip_prefix("view.") {
        return v != "rotateSpread"
            && (v.starts_with("fit") || v.starts_with("zoom") || v.ends_with("Spread") || v.ends_with("Page") || v == "goToPage");
    }
    !["panel.", "window.", "app.", "help."].iter().any(|p| id.starts_with(p))
}

/// The app-level ids studio mode allows: the view toggles (rulers, guides, frame edges …),
/// zooming and navigation, panels and windows — for looking, as the full interface has them. App
/// ids (dialogs, loading styles, saving, opening), help, screen modes and closing the window stay
/// refused; everything else goes on to the command filter.
pub fn studio_ui_command_allowed(id: &str) -> bool {
    if let Some(v) = id.strip_prefix("view.") {
        return !matches!(v, "screenMode" | "togglePresentation" | "togglePreview" | "rotateSpread");
    }
    if let Some(w) = id.strip_prefix("window.") {
        return !matches!(w, "close" | "newWindow");
    }
    !["app.", "help."].iter().any(|p| id.starts_with(p))
}

/// Which embed: 교정/교열 (correct text, move labelled frames) or the studio (the full interface,
/// changing paragraph-style definitions only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EmbedMode {
    #[default]
    Proofread,
    Studio,
}

/// One document the host opened, as a tab: its name, and whether its styles may change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocConfig {
    pub name: String,
    pub editable: bool,
}

/// What the host gave in `load`: the mode, the grid, each movable frame's vertical position
/// now, and (studio) the documents it opened and whether to show the interface.
#[derive(Clone, Debug)]
pub struct EmbedConfig {
    pub mode: EmbedMode,
    pub grid: Option<Grid>,
    /// label → its v ("line" | "top" | "middle" | "bottom"), as the source has it.
    pub frames: std::collections::BTreeMap<String, String>,
    /// Studio mode: the documents, in the order they were opened.
    pub documents: Vec<DocConfig>,
    /// Studio mode: the full interface (true, the default), or only the pages (false: 교정/교열's
    /// hidden chrome, no style edits, a click reports the paragraph style under it).
    pub chrome: bool,
    /// Without chrome (교정/교열, or a studio with `chrome: false`): the tools panel, holding only
    /// the tools the embed allows ([`TOOLS`], or [`STUDIO_TOOLS`]), or none (false). `load`'s
    /// default is true in 교정/교열 and false in the studio; here, true. A studio with its chrome
    /// has the chrome's own panel either way.
    pub tools: bool,
    /// The host's hover text for the tools panel's buttons, by tool id (`selection`, `type`,
    /// `hand`, `zoom`), in place of the editor's own. A tool not named keeps its own.
    pub tool_tips: BTreeMap<String, String>,
}

impl Default for EmbedConfig {
    fn default() -> Self {
        Self {
            mode: EmbedMode::default(),
            grid: None,
            frames: BTreeMap::new(),
            documents: Vec::new(),
            chrome: true,
            tools: true,
            tool_tips: BTreeMap::new(),
        }
    }
}

/// An embedded editor's state between frames (the change tracker's last look).
#[derive(Default)]
pub struct Embed {
    pub config: EmbedConfig,
    pub(crate) last_doc: Option<Arc<Document>>,
    pub(crate) last_spread: Option<usize>,
    pub(crate) last_tool: Option<&'static str>,
    /// The paragraph edit not reported yet.
    pub(crate) pending_text: Option<PendingText>,
    /// Studio mode: each open document's state, by its uid (stable across tab switches).
    pub(crate) studio: BTreeMap<u64, StudioDoc>,
    /// Events raised outside the poll (a paragraph picked by a click), sent with the next one.
    pub(crate) outbox: Vec<EmbedEvent>,
}

impl Embed {
    pub fn studio(&self) -> bool {
        self.config.mode == EmbedMode::Studio
    }

    /// Studio mode without its interface (`chrome: false`): only the pages.
    pub fn studio_bare(&self) -> bool {
        self.studio() && !self.config.chrome
    }

    /// 교정/교열 (begun with `embed_begin` in proofread mode, not the studio).
    pub fn proofread(&self) -> bool {
        self.config.mode == EmbedMode::Proofread
    }

    /// No chrome: 교정/교열, or a studio loaded with `chrome: false`.
    pub fn chromeless(&self) -> bool {
        !self.studio() || !self.config.chrome
    }

    /// An embed without chrome (교정/교열, or a studio with `chrome: false`) with its tools panel:
    /// the panel is drawn without the rest of the chrome.
    pub fn tools_alone(&self) -> bool {
        self.chromeless() && self.config.tools
    }

    /// The tools panel's hover text for tool `id`: the host's (`toolTips`), if it sent one.
    pub fn tool_tip(&self, id: &str) -> Option<&str> {
        self.config.tool_tips.get(id).map(String::as_str)
    }

    /// The tools this embed may select: [`tool_allowed`], or studio's [`studio_tool_allowed`].
    pub fn tool_filter(&self) -> fn(&str) -> bool {
        if self.studio() { studio_tool_allowed } else { tool_allowed }
    }

    /// The engine's command filter for this embed.
    pub fn command_filter(&self) -> fn(&str, &Value) -> bool {
        match (self.studio(), self.config.chrome) {
            (false, _) => command_allowed,
            (true, true) => studio_command_allowed,
            (true, false) => studio_bare_command_allowed,
        }
    }
}

/// One studio document: its name and editability (from the host), its paragraph styles as
/// loaded (each `styleChanged`'s `before`), and the change tracker's last look at it.
#[derive(Clone, Debug)]
pub(crate) struct StudioDoc {
    pub name: String,
    pub editable: bool,
    pub loaded: BTreeMap<String, Value>,
    pub last: Arc<Document>,
}

/// A paragraph being corrected, reported when the caret leaves it or after a second's pause.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingText {
    pub change: TextChange,
    /// When it last changed (egui time, seconds).
    pub at: f64,
}

/// One paragraph whose text changed: in `story`, or in one of its table cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextChange {
    pub story: StoryId,
    pub cell: Option<CellAddr>,
    pub para: usize,
}

/// The text area's 6 × 12 grid and body lines, per page (page coordinates, points).
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub columns: u32,
    pub rows: u32,
    pub line_height: f32,
    pub text_areas: Vec<[f32; 4]>,
    /// Where page 1's text starts, below the heading area (None: the text area's top).
    pub first_page_top: Option<f32>,
}

impl Grid {
    /// The area a frame on `page` (0-based) snaps inside: the text area, below the heading on page 1.
    pub fn area(&self, page: usize) -> Option<[f32; 4]> {
        let mut a = *self.text_areas.get(page)?;
        if page == 0
            && let Some(top) = self.first_page_top
        {
            a[1] = a[1].max(top);
        }
        Some(a)
    }
}

impl Grid {
    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            columns: v.get("columns")?.as_u64()? as u32,
            rows: v.get("rows")?.as_u64()? as u32,
            line_height: v.get("lineHeight")?.as_f64()? as f32,
            text_areas: v
                .get("textAreas")?
                .as_array()?
                .iter()
                .map(|a| {
                    let a = a.as_array()?;
                    Some([a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32, a.get(2)?.as_f64()? as f32, a.get(3)?.as_f64()? as f32])
                })
                .collect::<Option<Vec<_>>>()?,
            first_page_top: v.get("firstPageTop").and_then(Value::as_f64).map(|t| t as f32),
        })
    }
}

/// A frame's kind, from its label's prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Lead,
    Table,
    /// A picture book's speech bubble: a group (its shape and its text frame) moved freely, not on the grid.
    Bubble,
    /// A box the host lets the reader place (designcraft_rb's book cover back page: `place:text_0`,
    /// `place:image_1`, `place:qrcode`, `place:barcode`): a frame or a group moved and resized
    /// freely, as a bubble is, and the one kind studio mode leaves unlocked. Its text isn't a
    /// story the host knows, and its picture doesn't move inside it.
    Place,
    /// A picture book page's (or pastedown's) full-page picture: the frame stays where it is,
    /// the picture in it moves and scales (`contentMoved`), as an image's does.
    Picture,
}

impl Kind {
    pub fn of(label: &str) -> Option<Self> {
        match label.split_once(':')?.0 {
            "image" => Some(Self::Image),
            "lead" => Some(Self::Lead),
            "table" => Some(Self::Table),
            "bubble" => Some(Self::Bubble),
            "place" => Some(Self::Place),
            "picture" => Some(Self::Picture),
            _ => None,
        }
    }

    /// Whether a frame of this kind is dropped where it's let go, not snapped to the grid, and
    /// reported with its rect ([`EmbedEvent::FreeMoved`]): a bubble or a `place:` box.
    pub fn free(self) -> bool {
        matches!(self, Self::Bubble | Self::Place)
    }
}

/// Where a dropped frame lands on the grid, as the app writes it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub col: u32,
    pub width: u32,
    /// Height in body lines; None for a table (its height is its content's).
    pub lines: Option<u32>,
    /// "line" | "top" | "middle" | "bottom".
    pub v: &'static str,
    /// The snapped rect, page coordinates.
    pub rect: [f32; 4],
}

/// Snaps a frame dropped at `rect` (page coordinates) inside `area` to whole grid columns and body
/// lines, and to the nearest of the vertical positions open to it: top, middle, bottom, and (a
/// lead box or table that sat at its line, at `line_y`) its line. `columns`/`line_height` from Grid.
pub fn snap(kind: Kind, rect: [f32; 4], area: [f32; 4], columns: u32, line_height: f32, line_y: Option<f32>) -> Placement {
    let [ax0, ay0, ax1, ay1] = area;
    let col_w = (ax1 - ax0) / columns as f32;
    let width = (((rect[2] - rect[0]) / col_w).round() as u32).clamp(1, columns);
    let col = ((((rect[0] - ax0) / col_w).round() as i64) + 1).clamp(1, (columns - width + 1) as i64) as u32;
    let lines = (((rect[3] - rect[1]) / line_height).round() as u32).max(1);
    let h = if kind == Kind::Table { rect[3] - rect[1] } else { lines as f32 * line_height }.min(ay1 - ay0);
    let mut options = vec![("top", ay0), ("middle", ay0 + (ay1 - ay0 - h) / 2.0), ("bottom", ay1 - h)];
    if kind != Kind::Image
        && let Some(y) = line_y
    {
        options.push(("line", y));
    }
    let (v, y) = options.into_iter().min_by(|a, b| (a.1 - rect[1]).abs().total_cmp(&(b.1 - rect[1]).abs())).unwrap_or(("top", ay0));
    let x = ax0 + (col - 1) as f32 * col_w;
    Placement { col, width, lines: (kind != Kind::Table).then_some(lines), v, rect: [x, y, x + width as f32 * col_w, y + h] }
}

/// Which paragraphs differ between two versions of a story, by index, when it still has as many
/// paragraphs; None when a paragraph was added or removed (the embed undoes that edit).
pub fn changed_paragraphs(old: &[String], new: &[String]) -> Option<Vec<usize>> {
    (old.len() == new.len()).then(|| (0..new.len()).filter(|&i| old[i] != new[i]).collect())
}

/// The name the host knows a story by, from the label of a frame showing it: `story:main` →
/// "main", `lead:6` / `table:7` → the label itself. None for anything else.
pub fn story_name(label: &str) -> Option<String> {
    if let Some(n) = label.strip_prefix("story:") {
        return (!n.is_empty()).then(|| n.to_string());
    }
    matches!(Kind::of(label), Some(Kind::Lead | Kind::Table)).then(|| label.to_string())
}

/// Every named story of the document's pages (see [`story_name`]).
pub fn story_names(doc: &Document) -> BTreeMap<StoryId, String> {
    let mut out = BTreeMap::new();
    for sp in &doc.spreads {
        for item in &sp.items {
            item.walk(&mut |i| {
                if let (Some(t), Some(n)) = (i.text_frame(), story_name(&i.label)) {
                    out.entry(t.story).or_insert(n);
                }
            });
        }
    }
    out
}

/// A story's paragraphs as plain text.
pub fn paragraph_texts(story: &Story) -> Vec<String> {
    story.para_ranges().into_iter().map(|r| story.slice(r).to_string()).collect()
}

/// Each movable labelled frame on the document's pages (top level): label → (id, bounds). Not a
/// `picture:` frame, which stays where it is.
pub fn labelled_bounds(doc: &Document) -> BTreeMap<String, (ItemId, Rect)> {
    doc.spreads
        .iter()
        .flat_map(|sp| &sp.items)
        .filter(|i| Kind::of(&i.label).is_some_and(|k| k != Kind::Picture))
        .map(|i| (i.label.clone(), (i.id, i.bounds())))
        .collect()
}

/// A table's place among its story's tables, in text order (as the source map numbers them).
pub fn table_index(story: &Story, table: u64) -> Option<usize> {
    let mut order: Vec<(usize, u64)> = story.tables.keys().filter_map(|id| Some((story.table_anchor(*id)?, *id))).collect();
    order.sort();
    order.iter().position(|(_, id)| *id == table)
}

/// The paragraphs whose text changed from `last` to `cur`, stories and their table cells; Err with
/// the reason the embed refuses the edit: "paragraphs" (one added or removed) or "story" (text that
/// isn't in a story the host knows).
pub fn text_changes(last: &Document, cur: &Document) -> Result<Vec<TextChange>, &'static str> {
    fn diff(old: &Story, new: &Story, story: StoryId, cell: Option<CellAddr>, out: &mut Vec<TextChange>) -> Result<(), &'static str> {
        if old.text == new.text {
            return Ok(());
        }
        let changed = changed_paragraphs(&paragraph_texts(old), &paragraph_texts(new)).ok_or("paragraphs")?;
        out.extend(changed.into_iter().map(|para| TextChange { story, cell, para }));
        Ok(())
    }
    let names = story_names(cur);
    let mut out = Vec::new();
    for (sid, s) in &cur.stories {
        // A new story comes with a new frame, which the item check refuses.
        let Some(old) = last.stories.get(sid) else { continue };
        if Arc::ptr_eq(old, s) {
            continue;
        }
        let mut changes = Vec::new();
        diff(old, s, *sid, None, &mut changes)?;
        for (tid, t) in &s.tables {
            let Some(ot) = old.tables.get(tid) else { continue };
            let cols = t.columns.len().max(1);
            if Arc::ptr_eq(ot, t) || ot.columns.len() != t.columns.len() {
                continue;
            }
            for (k, (oc, c)) in ot.cells.iter().zip(&t.cells).enumerate() {
                diff(&oc.text, &c.text, *sid, Some(CellAddr { table: *tid, row: k / cols, col: k % cols }), &mut changes)?;
            }
        }
        if !changes.is_empty() && !names.contains_key(sid) {
            return Err("story");
        }
        out.extend(changes);
    }
    Ok(out)
}

fn items(doc: &Document) -> BTreeMap<ItemId, &Item> {
    let mut out = BTreeMap::new();
    for sp in &doc.spreads {
        for item in &sp.items {
            item.walk(&mut |i| {
                out.insert(i.id, i);
            });
        }
    }
    out
}

fn same_rect(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < 1e-3 && (a.y0 - b.y0).abs() < 1e-3 && (a.x1 - b.x1).abs() < 1e-3 && (a.y1 - b.y1).abs() < 1e-3
}

/// An item's rotation, shear and flip (what a move or resize leaves alone).
fn orientation(i: &Item) -> [f64; 3] {
    let [a, b, c, d, ..] = i.xf.as_coeffs();
    let (u, v) = (a.hypot(b), c.hypot(d));
    let shear = if u * v > 1e-12 { (a * c + b * d) / (u * v) } else { 0.0 };
    [b.atan2(a), shear, (a * d - b * c).signum()]
}

fn graphic_xf(i: &Item) -> Option<[f64; 6]> {
    match &i.content {
        Content::Graphic(g) => Some(g.xf.as_coeffs()),
        _ => None,
    }
}

/// Whether a placed graphic's transform (graphic → frame space) only scales and translates: no
/// rotation, shear or flip. The scale may differ between the axes.
fn upright(xf: [f64; 6]) -> bool {
    let [a, b, c, d, ..] = xf;
    xf.iter().all(|v| v.is_finite()) && b.abs() < 1e-6 && c.abs() < 1e-6 && a > 1e-9 && d > 1e-9
}

/// Whether a frame's picture may move inside it (`contentMoved`): an `image:` or `picture:` frame's.
pub fn content_movable(label: &str) -> bool {
    matches!(Kind::of(label), Some(Kind::Image | Kind::Picture))
}

/// Whether `o` → `i` is an image's or picture's content moved or scaled inside the frame, which
/// the embed allows (and reports as `contentMoved`): an `image:` or `picture:` frame still
/// holding a placed graphic, its transform changed and still upright ([`upright`]). The frame
/// itself unmoved is the caller's check.
fn content_moved(o: &Item, i: &Item) -> bool {
    content_movable(&i.label) && graphic_xf(o).is_some() && graphic_xf(i).is_some_and(|xf| upright(xf) && graphic_xf(o) != Some(xf))
}

/// A placed graphic's bounds on its spread: the whole graphic, the part its frame crops away
/// included. None for a frame without one. (A top-level item: its spread space is its parent's.)
pub fn graphic_bounds(i: &Item) -> Option<Rect> {
    let Content::Graphic(g) = &i.content else { return None };
    let (w, h) = g.size;
    Some((i.xf * g.xf).transform_rect_bbox(Rect::new(0.0, 0.0, w, h)))
}

/// The stories whose text (or a cell's) changed.
fn changed_stories(last: &Document, cur: &Document) -> BTreeSet<StoryId> {
    cur.stories
        .iter()
        .filter(|(sid, s)| last.stories.get(sid).is_none_or(|o| !Arc::ptr_eq(o, s) && (o.text != s.text || o.tables != s.tables)))
        .map(|(sid, _)| *sid)
        .collect()
}

/// Whether the items changed only as an embed allows from `last` to `cur`: labelled frames moved
/// or resized, and Smart Text Reflow's pages and frames of the primary story added or removed.
/// A `bubble:` group moves as one labelled frame; a `picture:` frame doesn't move at all. An
/// `image:` or `picture:` frame's placed graphic may move or scale inside the unmoved frame (the
/// content grabber, its handles, Object › Fitting), as long as it isn't rotated, sheared or
/// flipped ([`content_moved`]).
/// Ok holds the frames reflow added (to lock); Err(()) is any other change: a new or removed item,
/// an unlabelled item moved, a label changed, a labelled one rotated, sheared, flipped or re-cropped
/// (but an image's content moved as above).
#[allow(clippy::result_unit_err)]
pub fn structural_change(last: &Document, cur: &Document) -> Result<Vec<ItemId>, ()> {
    let primary = cur.settings.primary_story.or(last.settings.primary_story);
    let reflow = |i: &Item| primary.is_some() && i.text_frame().map(|t| t.story) == primary;
    let pages = cur.page_count().cmp(&last.page_count());
    let text = changed_stories(last, cur);
    let (old, new) = (items(last), items(cur));
    // Only a frame on the page itself, not one in a group, is reported (`content_moves`).
    let top: BTreeSet<ItemId> = cur.spreads.iter().flat_map(|sp| &sp.items).map(|i| i.id).collect();
    let mut added = Vec::new();
    for (id, i) in &new {
        let Some(o) = old.get(id) else {
            if reflow(i) && pages.is_gt() {
                added.push(*id);
                continue;
            }
            return Err(());
        };
        if o.label != i.label {
            return Err(());
        }
        let moved = !same_rect(o.bounds(), i.bounds());
        if Kind::of(&i.label) == Some(Kind::Picture) && moved {
            // A picture book's picture frame stays where the page puts it.
            return Err(());
        }
        if Kind::of(&i.label).is_some() {
            let recropped = !moved && graphic_xf(o) != graphic_xf(i) && !(top.contains(id) && content_moved(o, i));
            if orientation(o).iter().zip(orientation(i)).any(|(a, b)| (a - b).abs() > 1e-6) || recropped {
                return Err(());
            }
        } else if (moved && !i.text_frame().is_some_and(|t| text.contains(&t.story))) || graphic_xf(o) != graphic_xf(i) {
            // An auto-sizing frame grows with its text; nothing else moves an unlabelled item,
            // or the graphic in it.
            return Err(());
        }
    }
    let removed: Vec<_> = old.iter().filter(|(id, _)| !new.contains_key(id)).collect();
    if removed.iter().any(|(_, o)| !(reflow(o) && pages.is_lt())) {
        return Err(());
    }
    if !pages.is_eq() && added.is_empty() && removed.is_empty() {
        return Err(());
    }
    Ok(added)
}

/// An item as studio mode compares it: without its children (compared on their own), and, when
/// `resized` is given, with that item's geometry (a text frame growing with its restyled text).
fn bare(i: &Item, resized: Option<&Item>) -> Item {
    let mut b = i.clone();
    if let Content::Group { items } = &mut b.content {
        items.clear();
    }
    if let Some(r) = resized {
        b.xf = r.xf;
        b.shape = r.shape;
        b.path = r.path.clone();
    }
    b
}

/// Whether `o` → `i` is a `place:` item ([`Kind::Place`]) moved or resized, as studio allows:
/// its label kept, not rotated, sheared or flipped, and nothing else about it changed but its
/// geometry (a frame's path, text wrap path and gradient vectors, which a resize reshapes; a
/// group's transform) and, when it moved or resized, its picture's place in it (a frame that
/// refits its picture as it resizes). A group's children are compared on their own: a group
/// moves and resizes by its transform alone, so they stay as they were.
fn placed(o: &Item, i: &Item) -> bool {
    if o.label != i.label || Kind::of(&i.label) != Some(Kind::Place) {
        return false;
    }
    if orientation(o).iter().zip(orientation(i)).any(|(a, b)| (a - b).abs() > 1e-6) {
        return false;
    }
    let mut g = bare(i, Some(o));
    g.wrap.path = o.wrap.path.clone();
    g.fill.gradient_vector = o.fill.gradient_vector;
    g.stroke.gradient_vector = o.stroke.gradient_vector;
    if !same_rect(o.bounds(), i.bounds())
        && let (Content::Graphic(n), Content::Graphic(was)) = (&mut g.content, &o.content)
    {
        n.xf = was.xf;
    }
    g == bare(o, None)
}

/// Studio mode's backstop: whether `cur` differs from `last` only as a paragraph-style edit
/// leaves it, or a `place:` item's move or resize ([`placed`]). Allowed: the paragraph styles;
/// text frames resized when those changed (auto-size); `place:` items moved or resized; Smart
/// Text Reflow's pages and frames of the primary story; stories' frame lists and revisions.
/// Ok holds the frames reflow added (to lock); Err(()) is any other change — items, stories'
/// text or formatting, swatches, other styles, settings, anything else in the document (but the
/// id counter and the modification time).
#[allow(clippy::result_unit_err)]
pub fn studio_change(last: &Document, cur: &Document) -> Result<Vec<ItemId>, ()> {
    let restyled = last.styles.paragraph != cur.styles.paragraph;
    // Everything but the pages, the stories and the paragraph styles is as it was.
    let mut probe = last.clone();
    Arc::make_mut(&mut probe.styles).paragraph = cur.styles.paragraph.clone();
    probe.spreads = cur.spreads.clone();
    probe.stories = cur.stories.clone();
    // Reflow's new frames take ids; the items check below says whether they may.
    probe.next_id = cur.next_id;
    probe.modified = cur.modified;
    if probe != *cur {
        return Err(());
    }
    // The stories: the same ones, the same but for the frames they flow through.
    if last.stories.len() != cur.stories.len() {
        return Err(());
    }
    for (sid, s) in &cur.stories {
        let o = last.stories.get(sid).ok_or(())?;
        if Arc::ptr_eq(o, s) {
            continue;
        }
        let mut n = (**s).clone();
        n.frames = o.frames.clone();
        n.rev = o.rev;
        if n != **o {
            return Err(());
        }
    }
    let primary = cur.settings.primary_story;
    let reflow = |i: &Item| primary.is_some() && i.text_frame().map(|t| t.story) == primary;
    let pages = cur.page_count().cmp(&last.page_count());
    let (old, new) = (items(last), items(cur));
    let mut added = Vec::new();
    for (id, i) in &new {
        let Some(o) = old.get(id) else {
            if reflow(i) && pages.is_gt() {
                added.push(*id);
                continue;
            }
            return Err(());
        };
        if o == i || placed(o, i) {
            continue;
        }
        let resized = (restyled && o.text_frame().is_some() && i.text_frame().is_some()).then_some(*o);
        if bare(o, None) != bare(i, resized) {
            return Err(());
        }
    }
    let removed: Vec<_> = old.iter().filter(|(id, _)| !new.contains_key(id)).collect();
    if removed.iter().any(|(_, o)| !(reflow(o) && pages.is_lt())) {
        return Err(());
    }
    if !pages.is_eq() && added.is_empty() && removed.is_empty() {
        return Err(());
    }
    Ok(added)
}

/// Whether two versions of a document are the same but for the modification time: an edit that
/// changed nothing (a move of locked frames).
pub fn same_document(last: &Document, cur: &Document) -> bool {
    let mut probe = last.clone();
    probe.modified = cur.modified;
    probe == *cur
}

/// A labelled frame that moved: where it was and where it is (spread coordinates), and the page
/// it was on (which it snaps back onto).
#[derive(Clone, Debug, PartialEq)]
pub struct FrameMove {
    pub id: ItemId,
    pub label: String,
    pub kind: Kind,
    pub was: Rect,
    pub now: Rect,
    /// Absolute page index, its spread, and the page's left edge in that spread.
    pub page: usize,
    pub spread: SpreadRef,
    pub page_x: f64,
}

/// The labelled frames whose bounds changed from `last` to `cur`, but for one that only grew or
/// shrank with its text (auto-size).
pub fn frame_moves(last: &Document, cur: &Document) -> Vec<FrameMove> {
    let text = changed_stories(last, cur);
    let before = labelled_bounds(last);
    let mut out = Vec::new();
    for (label, (id, now)) in labelled_bounds(cur) {
        let Some(&(old_id, was)) = before.get(&label) else { continue };
        let Some(kind) = Kind::of(&label) else { continue };
        let autosized = cur.item(id).and_then(Item::text_frame).is_some_and(|t| text.contains(&t.story));
        if old_id != id || same_rect(was, now) || autosized {
            continue;
        }
        let Some(page) = last.page_of_item(id) else { continue };
        let Some((si, pi)) = last.page_loc(page) else { continue };
        let Some(p) = last.spreads.get(si).and_then(|s| s.pages.get(pi)) else { continue };
        out.push(FrameMove { id, label, kind, was, now, page, spread: SpreadRef::Doc(si), page_x: p.x });
    }
    out
}

/// The `image:` and `picture:` frames whose placed graphic moved or was scaled inside them from `last` to
/// `cur`, the frame itself unmoved (a frame that moved or resized is a [`frame_moves`] one only,
/// whatever its graphic did with it), as `ContentMoved`: the frame's and the whole graphic's
/// bounds in the coordinates of the frame's page.
pub fn content_moves(last: &Document, cur: &Document) -> Vec<EmbedEvent> {
    let before = items(last);
    let mut out = Vec::new();
    for sp in &cur.spreads {
        for i in &sp.items {
            let Some(o) = before.get(&i.id) else { continue };
            let frame = i.bounds();
            if o.label != i.label || !same_rect(o.bounds(), frame) || !content_moved(o, i) {
                continue;
            }
            let Some(content) = graphic_bounds(i) else { continue };
            let Some(page) = cur.page_of_item(i.id) else { continue };
            let Some(p) = cur.page_loc(page).and_then(|(si, pi)| cur.spreads.get(si)?.pages.get(pi)) else { continue };
            let rect = |r: Rect| [r.x0 - p.x, r.y0, r.width(), r.height()];
            out.push(EmbedEvent::ContentMoved { label: i.label.clone(), page, frame: rect(frame), content: rect(content) });
        }
    }
    out
}

/// What an embedded editor tells its host (embed_protocol turns these into messages).
#[derive(Clone, Debug, PartialEq)]
pub enum EmbedEvent {
    Loaded {
        spread_count: usize,
    },
    Spread(usize),
    TextEdited {
        story: String,
        paragraph: usize,
        text: String,
        cell: Option<(usize, usize, usize)>,
    },
    FrameMoved {
        label: String,
        placement: Placement,
    },
    /// A frame moved or resized freely (a `bubble:` speech bubble, a `place:` box; [`Kind::free`])
    /// and dropped: its label, the 0-based page it was on before the move, and its bounds now as
    /// `[x, y, width, height]` in points, in that page's coordinates (x past the page's width when
    /// it sits on the facing page). Not snapped. The host sees it as a `frameMoved` with a `rect`.
    FreeMoved {
        label: String,
        page: usize,
        rect: [f64; 4],
    },
    /// An `image:` or `picture:` frame's placed graphic moved or scaled inside the unmoved frame: its label, the
    /// frame's 0-based page, and the frame's and the whole graphic's bounds (the part cropped away
    /// included) as `[x, y, width, height]` in points, in that page's coordinates. Not snapped.
    ContentMoved {
        label: String,
        page: usize,
        frame: [f64; 4],
        content: [f64; 4],
    },
    Spreads(usize),
    Tool(&'static str),
    Rejected(&'static str),
    Error(String),
    /// Studio mode: a paragraph style's stored definition changed in `document` — as loaded
    /// (`before`) and now (`after`; equal to `before` when undone back; Null for none).
    StyleChanged {
        document: String,
        name: String,
        before: Value,
        after: Value,
    },
    /// Studio mode without chrome: a click picked the paragraph under it in `document`; `name`
    /// is its paragraph style (None: no text there).
    ParagraphSelected {
        document: String,
        name: Option<String>,
    },
    /// 교정/교열: a click landed on a typeset formula (an anchored object labelled `math:…`).
    /// `rect` is its box as `[x, y, width, height]` in CSS pixels in the embed's viewport. The
    /// click placed no caret.
    FormulaSelected {
        label: String,
        rect: [f64; 4],
    },
    /// 교정/교열: a bare arrow key (its DOM name, `ArrowRight`) reached the canvas with nothing
    /// it can move; the tool didn't see it.
    UnusedKey(&'static str),
}

/// An arrow key's DOM name (egui's own is `Right`).
pub fn arrow_name(key: egui::Key) -> Option<&'static str> {
    match key {
        egui::Key::ArrowLeft => Some("ArrowLeft"),
        egui::Key::ArrowRight => Some("ArrowRight"),
        egui::Key::ArrowUp => Some("ArrowUp"),
        egui::Key::ArrowDown => Some("ArrowDown"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: [f32; 4] = [60.0, 100.0, 360.0, 580.0]; // 300 wide (50 a column), 480 tall

    #[test]
    fn only_the_type_and_selection_tools() {
        assert!(tool_allowed("type") && tool_allowed("selection"));
        assert!(!tool_allowed("directSelection") && !tool_allowed("pen") && !tool_allowed("rectangle"));
    }

    #[test]
    fn formatting_and_object_commands_are_refused_text_and_view_are_not() {
        for id in [
            "type.bold",
            "type.char",
            "type.kernStep",
            "style.paragraph.apply",
            "object.delete",
            "object.lock",
            "object.unlockAll",
            "object.label",
            "frame.create",
            "edit.paste",
            "table.insertRow",
            "file.save",
            "file.export",
            "layout.overrideParentItems",
        ] {
            assert!(!command_allowed(id, &Value::Null), "{id}");
        }
        for id in [
            "text.insert",
            "text.delete",
            "edit.undo",
            "edit.redo",
            "view.fitSpread",
            "selection.set",
            "transform.move",
            "transform.resize",
            "file.openBytes",
            "file.close",
        ] {
            assert!(command_allowed(id, &Value::Null), "{id}");
        }
    }

    #[test]
    fn fitting_is_allowed_but_fit_frame_to_content() {
        use serde_json::json;
        for mode in ["fillProportionally", "fitProportionally", "fitContentToFrame", "centerContent"] {
            assert!(command_allowed("object.fit", &json!({"mode": mode})), "{mode}");
        }
        assert!(command_allowed("object.fit", &json!({})), "fitProportionally by default");
        assert!(!command_allowed("object.fit", &json!({"mode": "fitFrameToContent", "axis": "height"})));
        assert!(!command_allowed("object.fittingOptions", &json!({"autoFit": true})));
        assert!(!studio_command_allowed("object.fit", &json!({"mode": "fillProportionally"})), "nor in studio");
    }

    #[test]
    fn studio_tools_are_selection_hand_and_zoom() {
        for id in ["selection", "hand", "zoom"] {
            assert!(studio_tool_allowed(id), "{id}");
        }
        for id in ["type", "directSelection", "pen", "rectangleFrame", "page", "gap", ""] {
            assert!(!studio_tool_allowed(id), "{id}");
        }
    }

    #[test]
    fn studio_allows_view_selection_queries_and_undo_but_not_text_or_objects() {
        use serde_json::json;
        let none = json!({});
        for id in [
            "edit.undo",
            "edit.redo",
            "view.fitSpread",
            "view.zoomIn",
            "selection.set",
            "edit.deselectAll",
            "document.list",
            "style.list",
            "file.openBytes",
            "file.close",
            "file.activate",
            "object.findByLabel",
            "story.links",
            // the queries the interface runs (Find Font on open, the panels, the status bar)
            "font.list",
            "preflight.run",
            "story.get",
            "type.selectionAttrs",
            "strokeStyle.list",
            "layer.activate",
            "find.find",
            "tool.list",
            "edit.copy",
            "edit.cancelPreview",
            "edit.commitPreview",
        ] {
            assert!(studio_command_allowed(id, &none), "{id}");
        }
        for id in [
            "text.insert",
            "text.delete",
            "text.placeCaret",
            "edit.paste",
            "edit.cut",
            "transform.rotate",
            "transform.scale",
            "story.setText",
            "find.change",
            "changes.accept",
            "note.new",
            "style.paragraph.create",
            "style.paragraph.delete",
            "style.paragraph.redefine",
            "style.paragraph.apply",
            "style.breakLink",
            "style.character.create",
            "style.character.edit",
            "style.character.apply",
            "swatch.create",
            "swatch.new",
            "type.bold",
            "object.delete",
            "frame.create",
            "page.insert",
            "layout.overrideParentItems",
            "layer.new",
            "file.save",
            "file.export",
            "file.new",
            // what studio refuses although it isn't undoable: files, books, libraries, the app
            "file.open",
            "file.saveAs",
            "file.saveACopy",
            "file.exportPdf",
            "file.exportIdml",
            "file.print",
            "file.package",
            "file.serialize",
            "file.revert",
            "file.recovery.open",
            "book.open",
            "book.exportPdf",
            "library.open",
            "library.add",
            "prefs.set",
            "app.links",
            "color.settings",
            "font.addFolder",
            "swatch.save",
            "snippet.export",
            "conveyor.collect",
            "data.preview",
            "data.preview.stop",
            "text.select",
            "text.selectWord",
            "text.exitToFrame",
            "edit.preview",
        ] {
            assert!(!studio_command_allowed(id, &none), "{id}");
        }
    }

    #[test]
    fn studio_allows_every_command_that_leaves_the_history_alone_but_the_refused_ones() {
        use serde_json::json;
        let none = json!({});
        for c in designcraft_engine::cmd::command_specs() {
            let expected = if c.id == "style.paragraph.edit" {
                false // with no attributes named: see the allow-list test
            } else {
                STUDIO_ALLOWED.contains(&c.id) || STUDIO_MOVES.contains(&c.id) || (!c.undoable && !studio_refused(c.id) && c.id != "edit.preview")
            };
            if c.id != "style.paragraph.edit" {
                assert_eq!(studio_command_allowed(c.id, &none), expected, "{}", c.id);
            }
        }
    }

    #[test]
    fn a_studio_live_preview_runs_only_what_studio_allows() {
        use serde_json::json;
        let preview =
            |command: &str, params: Value| studio_command_allowed("edit.preview", &json!({"label": "x", "command": command, "params": params}));
        assert!(preview("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 12}})));
        assert!(!preview("style.paragraph.edit", json!({"name": "Body", "chars": {"leading": 18}})));
        assert!(!preview("style.paragraph.edit", json!({"name": "Body", "rename": "X"})));
        assert!(preview("transform.move", json!({"dx": 10})), "a place: box's drag");
        assert!(!preview("transform.move", json!({"dx": 10, "content": true})));
        assert!(!preview("transform.rotate", json!({"angle": 10})));
        assert!(!preview("text.insert", json!({"text": "x"})));
        assert!(!preview("edit.preview", json!({"command": "font.list"})));
        assert!(!preview("", json!({})));
    }

    #[test]
    fn studio_edits_a_paragraph_style_only_through_the_allow_listed_attributes() {
        use serde_json::json;
        let ok = |p: Value| studio_command_allowed("style.paragraph.edit", &p);
        assert!(ok(
            json!({"name": "Body", "chars": {"fontFamily": "Noto Serif KR", "fontStyle": "Bold", "size": 11, "tracking": -10, "fill": "[Black]"}})
        ));
        assert!(ok(json!({"name": "Body", "para": {"align": "center", "leftIndent": 6, "rightIndent": 6, "firstLineIndent": 10}})));
        assert!(ok(json!({"name": "Body", "chars": {"size": 11}, "para": {"align": "left"}})));
        assert!(ok(json!({"name": "Body"})));
        for p in [
            json!({"chars": {"size": 11}}),
            json!({"name": 3, "chars": {"size": 11}}),
            json!({"name": "Body", "rename": "X"}),
            json!({"name": "Body", "basedOn": "Other"}),
            json!({"name": "Body", "basedOn": null}),
            json!({"name": "Body", "nextStyle": "Other"}),
            json!({"name": "Body", "chars": {"leading": 18}}),
            json!({"name": "Body", "chars": {"size": 11, "stroke": "[Black]"}}),
            json!({"name": "Body", "chars": {"font_family": "X"}}),
            json!({"name": "Body", "chars": {"FontFamily": "X"}}),
            json!({"name": "Body", "chars": {"fontfamily": "X"}}),
            json!({"name": "Body", "para": {"left_indent": 6}}),
            json!({"name": "Body", "para": {"spaceBefore": 6}}),
            json!({"name": "Body", "para": {"spaceAfter": 6}}),
            json!({"name": "Body", "para": {"hyphenate": false}}),
            json!({"name": "Body", "para": {"keepWithNext": 2}}),
            json!({"name": "Body", "chars": "size"}),
            json!({"name": "Body", "para": ["align"]}),
            json!("Body"),
            Value::Null,
        ] {
            assert!(!ok(p.clone()), "{p}");
        }
    }

    #[test]
    fn studio_ui_allows_view_toggles_panels_and_windows_not_files_screen_modes_or_app() {
        for id in [
            "view.rulers",
            "view.frameEdges",
            "view.guides",
            "view.fitSpread",
            "panel.show",
            "window.panel",
            "window.workspace",
            "window.nextDocument",
        ] {
            assert!(studio_ui_command_allowed(id), "{id}");
        }
        for id in [
            "view.screenMode",
            "view.togglePresentation",
            "view.togglePreview",
            "view.rotateSpread",
            "app.loadParagraphStyles",
            "app.preferences",
            "app.openDialog",
            "app.newDocumentDialog",
            "app.save",
            "help.about",
            "window.close",
            "window.newWindow",
        ] {
            assert!(!studio_ui_command_allowed(id), "{id}");
        }
    }

    #[test]
    fn view_toggles_panels_and_windows_are_refused_navigation_is_not() {
        for id in [
            "view.rulers",
            "view.frameEdges",
            "view.screenMode",
            "view.togglePresentation",
            "view.rotateSpread",
            "panel.show",
            "window.panel",
            "app.preferences",
        ] {
            assert!(!ui_command_allowed(id), "{id}");
        }
        for id in [
            "view.fitSpread",
            "view.zoomIn",
            "view.zoom",
            "view.nextSpread",
            "view.firstPage",
            "view.goToPage",
            "text.insert",
            "edit.undo",
            "tool.select",
            "file.openBytes",
        ] {
            assert!(ui_command_allowed(id), "{id}");
        }
    }

    #[test]
    fn place_labels_are_a_free_frame_kind_without_a_story_or_moving_content() {
        for label in ["place:barcode", "place:qrcode", "place:text_0", "place:image_1"] {
            assert_eq!(Kind::of(label), Some(Kind::Place), "{label}");
            assert_eq!(story_name(label), None, "{label}: no text edits through it");
            assert!(!content_movable(label), "{label}");
        }
        assert_eq!(Kind::of("place"), None);
        assert!(Kind::Place.free() && Kind::Bubble.free());
        assert!(!Kind::Image.free() && !Kind::Lead.free() && !Kind::Table.free() && !Kind::Picture.free());
    }

    #[test]
    fn bubble_labels_are_a_frame_kind() {
        assert_eq!(Kind::of("bubble:7.0"), Some(Kind::Bubble));
        assert_eq!(Kind::of("bubble"), None);
        assert_eq!(story_name("bubble:7.0"), None); // its text story stays unnamed: the embed rejects text edits there
    }

    #[test]
    fn picture_labels_are_a_frame_kind_whose_content_moves() {
        assert_eq!(Kind::of("picture:0"), Some(Kind::Picture));
        assert_eq!(story_name("picture:0"), None);
        assert!(content_movable("picture:0") && content_movable("image:4"));
        assert!(!content_movable("table:7") && !content_movable("bubble:1") && !content_movable("lead:6") && !content_movable("story:main"));
    }

    #[test]
    fn a_drop_snaps_to_columns_lines_and_the_nearest_position() {
        let p = snap(Kind::Image, [112.0, 108.0, 262.0, 283.0], AREA, 6, 22.0, None); // ~3 columns from col 2, ~8 lines, near the top
        assert_eq!((p.col, p.width, p.lines, p.v), (2, 3, Some(8), "top"));
        assert_eq!(p.rect, [110.0, 100.0, 260.0, 276.0]);
        let bottom = snap(Kind::Image, [60.0, 400.0, 360.0, 570.0], AREA, 6, 22.0, Some(400.0));
        assert_eq!(bottom.v, "bottom"); // an image never sits at its line
    }

    #[test]
    fn a_lead_box_or_table_can_go_back_to_its_line() {
        assert_eq!(snap(Kind::Lead, [210.0, 302.0, 360.0, 390.0], AREA, 6, 22.0, Some(300.0)).v, "line");
        let table = snap(Kind::Table, [210.0, 300.0, 360.0, 378.0], AREA, 6, 22.0, Some(300.0)); // its line 0 away, middle (301) 1
        assert_eq!((table.v, table.lines, table.rect[3] - table.rect[1]), ("line", None, 78.0)); // a table keeps its height
    }

    #[test]
    fn width_and_column_stay_inside_the_grid() {
        let p = snap(Kind::Image, [300.0, 100.0, 420.0, 200.0], AREA, 6, 22.0, None);
        assert!(p.col + p.width - 1 <= 6);
    }

    #[test]
    fn page_one_snaps_below_the_heading() {
        let grid = Grid { columns: 6, rows: 12, line_height: 22.0, text_areas: vec![AREA, AREA], first_page_top: Some(190.0) };
        assert_eq!(grid.area(0).map(|a| a[1]), Some(190.0));
        assert_eq!(grid.area(1).map(|a| a[1]), Some(100.0));
    }

    #[test]
    fn changed_paragraphs_by_index_or_none_when_the_count_changes() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(changed_paragraphs(&a(&["가", "나", "다"]), &a(&["가", "나!", "다"])), Some(vec![1]));
        assert_eq!(changed_paragraphs(&a(&["가", "나"]), &a(&["가", "나", ""])), None);
    }

    fn ids(groups: &[Vec<designcraft_tools::ToolInfo>]) -> Vec<Vec<&'static str>> {
        groups.iter().map(|g| g.iter().map(|t| t.id).collect()).collect()
    }

    #[test]
    fn the_tools_panel_holds_only_the_tools_the_embed_allows() {
        // A separator stays between two kept groups; empty groups and doubled, leading or
        // trailing separators go.
        assert_eq!(ids(&tool_groups(tool_allowed)), vec![vec!["selection"], vec![], vec!["type"]]);
        assert_eq!(ids(&tool_groups(studio_tool_allowed)), vec![vec!["selection"], vec![], vec!["hand"], vec!["zoom"]]);
        // The full app: every group, as the catalogue has them.
        let all = tool_groups(|_| true);
        assert_eq!(all.len(), designcraft_tools::TOOL_GROUPS.len());
        assert!(all.iter().zip(designcraft_tools::TOOL_GROUPS).all(|(a, b)| a.len() == b.len()));
    }

    #[test]
    fn a_flyout_keeps_only_its_allowed_tools() {
        let type_group = tool_groups(tool_allowed).into_iter().find(|g| g.iter().any(|t| t.id == "type")).unwrap();
        assert_eq!(type_group.len(), 1, "no Type on a Path, no vertical type: no flyout");
    }

    #[test]
    fn too_few_tools_to_fold_into_two_columns() {
        assert!(!foldable(&tool_groups(tool_allowed)));
        assert!(!foldable(&tool_groups(studio_tool_allowed)));
        assert!(foldable(&tool_groups(|_| true)));
    }

    #[test]
    fn a_proofread_embed_draws_its_tools_alone_unless_told_not_to() {
        let embed = |config: EmbedConfig| Embed { config, ..Default::default() };
        assert!(embed(EmbedConfig::default()).tools_alone());
        assert!(!embed(EmbedConfig { tools: false, ..Default::default() }).tools_alone());
        // With its chrome, the studio's tools panel is the chrome's; without, the host asks for it.
        assert!(!embed(EmbedConfig { mode: EmbedMode::Studio, ..Default::default() }).tools_alone());
        assert!(!embed(EmbedConfig { mode: EmbedMode::Studio, chrome: false, tools: false, ..Default::default() }).tools_alone());
        assert!(embed(EmbedConfig { mode: EmbedMode::Studio, chrome: false, tools: true, ..Default::default() }).tools_alone());
    }

    #[test]
    fn the_host_words_the_tools_hover_text() {
        let tips = [("selection".to_string(), "선택".to_string()), ("nope".to_string(), "x".to_string())].into();
        let e = Embed { config: EmbedConfig { tool_tips: tips, ..Default::default() }, ..Default::default() };
        assert_eq!(e.tool_tip("selection"), Some("선택"));
        assert_eq!(e.tool_tip("type"), None, "the editor's own");
    }

    #[test]
    fn studio_moves_and_resizes_frames_but_not_copies_or_content() {
        use serde_json::json;
        for f in [studio_command_allowed, studio_bare_command_allowed] {
            assert!(f("transform.move", &json!({"dx": 10, "dy": 0})));
            assert!(f("transform.move", &json!({"dx": 10, "dy": 0, "copy": false, "toSpread": 0})));
            assert!(f("transform.resize", &json!({"from": [0, 0, 10, 10], "to": [0, 0, 20, 20], "distribute": false})));
            assert!(!f("transform.move", &json!({"dx": 10, "dy": 0, "copy": true})));
            assert!(!f("transform.move", &json!({"dx": 10, "dy": 0, "content": true})));
            assert!(!f("transform.resize", &json!({"from": [0, 0, 10, 10], "to": [0, 0, 20, 20], "content": true})));
            for id in ["transform.rotate", "transform.set", "transform.shear", "object.fit"] {
                assert!(!f(id, &json!({})), "{id}");
            }
        }
    }

    mod app {
        use super::super::*;
        use crate::{DesignApp, Inbox, Services};
        use designcraft_engine::Session;
        use designcraft_tools::{CanvasLayout, PointerEvent, PointerKind};
        use serde_json::json;

        /// An app with a document holding an unlabelled text frame and one labelled `image:1`,
        /// in embed mode. Returns (app, the unlabelled frame, its story, the labelled frame).
        fn embedded() -> (DesignApp, u64, u64, u64) {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({})).unwrap();
            let body = app.run("frame.create", json!({"rect": [36, 36, 300, 200], "content": "text", "text": "본문"})).unwrap();
            let image = app.run("frame.create", json!({"rect": [36, 300, 300, 400], "content": "text"})).unwrap();
            let image_id = image["id"].as_u64().unwrap();
            app.run("object.label", json!({"label": "image:1", "ids": [image_id]})).unwrap();
            app.embed_begin(EmbedConfig::default());
            (app, body["id"].as_u64().unwrap(), body["story"].as_u64().unwrap(), image_id)
        }

        #[test]
        fn paragraph_styles_are_the_stored_definitions_and_diff_by_one_edit() {
            let mut app = DesignApp::new(Session::new(), Services::default());
            app.run("file.new", json!({})).unwrap();
            app.run("style.paragraph.create", json!({"name": "Body", "chars": {"size": 10}})).unwrap();
            app.run("style.paragraph.create", json!({"name": "Head", "basedOn": "Body", "chars": {"size": 20}})).unwrap();
            let before = paragraph_styles(&app.session.active().unwrap().doc);
            assert_eq!(before["Body"]["name"], "Body");
            assert_eq!(before["Head"]["basedOn"], "Body");
            assert_eq!(before["Head"]["chars"]["size"], 20.0);
            // The stored definition, not the resolved one: Head names no font of its own.
            assert!(before["Head"]["chars"].get("fontFamily").is_none());
            app.run("style.paragraph.edit", json!({"name": "Body", "para": {"align": "center"}})).unwrap();
            let after = paragraph_styles(&app.session.active().unwrap().doc);
            let changed: Vec<&String> = after.keys().filter(|k| before.get(*k) != after.get(*k)).collect();
            assert_eq!(changed, ["Body"]);
            assert_eq!(after["Body"]["para"]["align"], "center");
            assert_eq!(after["Body"]["chars"], before["Body"]["chars"]);
        }

        fn locked(app: &DesignApp, id: u64) -> bool {
            let st = app.session.active().unwrap();
            let mut found = None;
            for sp in &st.doc.spreads {
                for item in &sp.items {
                    item.walk(&mut |i| {
                        if i.id.0 == id {
                            found = Some(i.locked);
                        }
                    });
                }
            }
            found.unwrap()
        }

        fn refused(r: Result<serde_json::Value, String>) -> bool {
            r.is_err_and(|e| e.contains("not available here"))
        }

        const LINE: f32 = 22.0;

        /// A grid whose text area is each page inside 36 pt margins.
        fn grid_of(app: &DesignApp) -> Grid {
            let d = &app.session.active().unwrap().doc;
            let text_areas = d.pages().map(|(_, _, p)| [36.0, 36.0, p.width as f32 - 36.0, p.height as f32 - 36.0]).collect();
            Grid { columns: 6, rows: 12, line_height: LINE, text_areas, first_page_top: None }
        }

        /// A one-page document whose primary text frame is labelled `story:main` and holds two
        /// paragraphs, in embed mode. Returns (app, the main story).
        fn text_doc() -> (DesignApp, u64) {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 1, "primaryTextFrame": true})).unwrap();
            let doc = app.session.active().unwrap().doc.clone();
            let sid = doc.settings.primary_story.unwrap();
            let frame = doc.story(sid).unwrap().frames[0];
            app.run("object.label", json!({"label": "story:main", "ids": [frame.0]})).unwrap();
            app.run("text.select", json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            app.run("text.insert", json!({"text": "첫 문단\n둘째 문단"})).unwrap();
            let grid = grid_of(&app);
            app.embed_begin(EmbedConfig { grid: Some(grid), ..Default::default() });
            (app, sid.0)
        }

        /// Three facing pages with an `image:1` frame on page 2 (the left page of spread 1), in
        /// embed mode. Returns (app, the frame).
        fn frame_doc() -> (DesignApp, u64) {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 3, "facingPages": true})).unwrap();
            let x = app.session.active().unwrap().doc.spreads[1].pages[0].x;
            let image = app.run("frame.create", json!({"spread": 1, "rect": [x + 60.0, 80.0, x + 260.0, 260.0], "content": "graphic"})).unwrap();
            let id = image["id"].as_u64().unwrap();
            app.run("object.label", json!({"label": "image:1", "ids": [id]})).unwrap();
            let grid = grid_of(&app);
            app.embed_begin(EmbedConfig { grid: Some(grid), ..Default::default() });
            (app, id)
        }

        fn paragraphs(app: &DesignApp, story: u64) -> Vec<String> {
            paragraph_texts(app.session.active().unwrap().doc.story(designcraft_doc::StoryId(story)).unwrap())
        }

        fn bounds(app: &DesignApp, id: u64) -> designcraft_geom::Rect {
            app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().bounds()
        }

        fn close(a: [f64; 4], b: [f32; 4]) -> bool {
            a.iter().zip(b).all(|(a, b)| (*a as f32 - b).abs() < 0.01)
        }

        /// Two frames grouped on spread 1 (the left page), the group labelled `label` when given.
        fn grouped(app: &mut DesignApp, label: Option<&str>) -> u64 {
            let x = app.session.active().unwrap().doc.spreads[1].pages[0].x;
            let a = app.run("frame.create", json!({"spread": 1, "rect": [x + 300.0, 300.0, x + 400.0, 360.0], "content": "graphic"})).unwrap();
            let b = app.run("frame.create", json!({"spread": 1, "rect": [x + 320.0, 310.0, x + 380.0, 350.0], "content": "graphic"})).unwrap();
            let ids = json!([a["id"].as_u64().unwrap(), b["id"].as_u64().unwrap()]);
            let g = app.run("object.group", json!({"ids": ids})).unwrap()["id"].as_u64().unwrap();
            if let Some(l) = label {
                app.run("object.label", json!({"label": l, "ids": [g]})).unwrap();
            }
            g
        }

        #[test]
        fn a_moved_bubble_group_is_allowed_but_an_unlabelled_group_is_not() {
            for (label, allowed) in [(Some("bubble:1"), true), (None, false)] {
                let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
                app.run("file.new", json!({"pages": 3, "facingPages": true})).unwrap();
                let g = grouped(&mut app, label);
                let last = app.session.active().unwrap().doc.clone();
                app.session.execute("transform.move", &json!({"ids": [g], "dx": 30, "dy": 20})).unwrap();
                let cur = app.session.active().unwrap().doc.clone();
                assert_eq!(structural_change(&last, &cur).is_ok(), allowed, "{label:?}");
                if allowed {
                    assert_eq!(structural_change(&last, &cur), Ok(vec![]));
                }
            }
        }

        #[test]
        fn stories_are_named_by_their_frames_labels() {
            assert_eq!(story_name("story:main").as_deref(), Some("main"));
            assert_eq!(story_name("lead:6").as_deref(), Some("lead:6"));
            assert_eq!(story_name("table:7").as_deref(), Some("table:7"));
            assert_eq!(story_name("image:4"), None);
            assert_eq!(story_name(""), None);
            let (app, story) = text_doc();
            let names = story_names(&app.session.active().unwrap().doc);
            assert_eq!(names.get(&designcraft_doc::StoryId(story)).map(String::as_str), Some("main"));
        }

        #[test]
        fn a_text_edit_is_reported_after_a_pause() {
            let (mut app, story) = text_doc();
            let end = "첫 문단".len();
            app.run("text.select", json!({"story": story, "anchor": end, "focus": end})).unwrap();
            app.run("text.insert", json!({"text": "!"})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![]);
            assert_eq!(app.embed_poll(1.5), vec![EmbedEvent::TextEdited { story: "main".into(), paragraph: 0, text: "첫 문단!".into(), cell: None }]);
            assert_eq!(app.embed_poll(3.0), vec![], "reported once");
        }

        #[test]
        fn moving_the_caret_out_flushes_the_edit() {
            let (mut app, story) = text_doc();
            let end = "첫 문단".len();
            app.run("text.select", json!({"story": story, "anchor": end, "focus": end})).unwrap();
            app.run("text.insert", json!({"text": "!"})).unwrap();
            let next = "첫 문단!\n".len();
            app.run("text.select", json!({"story": story, "anchor": next, "focus": next})).unwrap();
            assert_eq!(app.embed_poll(0.1), vec![EmbedEvent::TextEdited { story: "main".into(), paragraph: 0, text: "첫 문단!".into(), cell: None }]);
        }

        #[test]
        fn a_new_paragraph_is_undone() {
            let (mut app, story) = text_doc();
            app.run("text.select", json!({"story": story, "anchor": 2, "focus": 2})).unwrap();
            app.run("text.insert", json!({"text": "\n"})).unwrap();
            assert_eq!(paragraphs(&app, story).len(), 3);
            assert_eq!(app.embed_poll(0.0), vec![EmbedEvent::Rejected("paragraphs")]);
            assert_eq!(paragraphs(&app, story), vec!["첫 문단", "둘째 문단"]);
            assert_eq!(app.embed_poll(2.0), vec![], "nothing pending");
        }

        #[test]
        fn a_dragged_bubble_moves_freely_and_reports_where() {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 3, "facingPages": true})).unwrap();
            let group_id = grouped(&mut app, Some("bubble:7.0"));
            let grid = grid_of(&app);
            app.embed_begin(EmbedConfig { grid: Some(grid), ..Default::default() });
            let (page_before, page_x, start_x, centre) = {
                let d = &app.session.active().unwrap().doc;
                let id = designcraft_doc::ItemId(group_id);
                let b = d.item(id).unwrap().bounds();
                let c = b.center();
                let page_x = d.spreads[1].pages[0].x;
                let r = CanvasLayout::new(d, false).page_rect(d, 1).unwrap();
                (d.page_of_item(id).unwrap(), page_x, b.x0, (r.x0 + (c.x - page_x), r.y0 + c.y))
            };
            let v = app.view_info();
            let (x, y) = centre;
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Down, x, y), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Drag, x + 60.0, y + 45.0), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Drag, x + 120.0, y + 90.0), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Up, x + 120.0, y + 90.0), v);
            let events = app.embed_poll(0.0);
            let [EmbedEvent::FreeMoved { label, page, rect }] = events.as_slice() else { panic!("{events:?}") };
            assert_eq!(label, "bubble:7.0");
            assert_eq!(*page, page_before); // the page it was on before the move
            // Not snapped to the grid: the event's rect is the group's bounds now, in that page's coordinates.
            let b = bounds(&app, group_id);
            assert!(close(
                [b.x0 - page_x, b.y0, b.x1 - page_x, b.y1],
                [rect[0] as f32, rect[1] as f32, (rect[0] + rect[2]) as f32, (rect[1] + rect[3]) as f32]
            ));
            // x moved by the drag. y may land a point or two off the drag (smart guides), so x only.
            assert!((rect[0] - (start_x - page_x + 120.0)).abs() < 0.5, "{rect:?}");
        }

        #[test]
        fn a_move_snaps_to_the_grid() {
            let (mut app, id) = frame_doc();
            app.session.execute("transform.move", &json!({"ids": [id], "dx": 37, "dy": 101})).unwrap();
            let moved = bounds(&app, id);
            let (page_x, grid) = (app.session.active().unwrap().doc.spreads[1].pages[0].x, grid_of(&app));
            let rect = [(moved.x0 - page_x) as f32, moved.y0 as f32, (moved.x1 - page_x) as f32, moved.y1 as f32];
            let expected = snap(Kind::Image, rect, grid.area(1).unwrap(), 6, LINE, None);
            assert_eq!(app.embed_poll(0.0), vec![EmbedEvent::FrameMoved { label: "image:1".into(), placement: expected.clone() }]);
            let b = bounds(&app, id);
            let r = expected.rect;
            assert!(close([b.x0 - page_x, b.y0, b.x1 - page_x, b.y1], r), "{b:?} vs {r:?}");
            assert_eq!(app.embed_poll(0.1), vec![], "the snap isn't a move of its own");
            // One undo takes back the move and its snap.
            app.run("edit.undo", json!({})).unwrap();
            assert!((bounds(&app, id).x0 - (page_x + 60.0)).abs() < 0.01);
        }

        #[test]
        fn no_events_while_dragging() {
            let (mut app, id) = frame_doc();
            {
                let st = app.session.active_mut().unwrap();
                st.interaction = Some(designcraft_engine::Interaction {
                    label: "Move".into(),
                    doc: st.doc.clone(),
                    selection: st.selection.clone(),
                    preview: None,
                    revision: st.revision,
                });
            }
            app.session.execute("transform.move", &json!({"ids": [id], "dx": 40, "dy": 40})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![]);
            app.session.active_mut().unwrap().interaction = None;
            assert!(matches!(app.embed_poll(0.1).as_slice(), [EmbedEvent::FrameMoved { .. }]));
        }

        #[test]
        fn the_backstop_undoes_anything_else() {
            let (mut app, _) = frame_doc();
            let count = |app: &DesignApp| app.session.active().unwrap().doc.spreads.iter().map(|s| s.items.len()).sum::<usize>();
            let before = count(&app);
            app.session.execute_trusted("frame.create", &json!({"rect": [40, 40, 200, 200], "content": "text"})).unwrap();
            assert_eq!(count(&app), before + 1);
            assert_eq!(app.embed_poll(0.0), vec![EmbedEvent::Rejected("change")]);
            assert_eq!(count(&app), before);
        }

        /// A 200 × 100 px graphic, as a PNG.
        fn png_base64() -> String {
            let png = designcraft_render::Rendered { width: 200, height: 100, pixels: vec![200u8; 200 * 100 * 4] }.to_png();
            designcraft_engine::cmd::base64_encode(&png)
        }

        /// Three facing pages with a 200 × 180 pt frame on page 2 (0-based 1, the left page of
        /// spread 1) holding a placed 200 × 100 px graphic, the frame labelled `label` when given;
        /// not yet embedded. Returns (app, the frame).
        fn placed(label: Option<&str>) -> (DesignApp, u64) {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 3, "facingPages": true})).unwrap();
            let x = app.session.active().unwrap().doc.spreads[1].pages[0].x;
            let frame = app.run("frame.create", json!({"spread": 1, "rect": [x + 60.0, 80.0, x + 260.0, 260.0], "content": "graphic"})).unwrap();
            let id = frame["id"].as_u64().unwrap();
            app.run("file.place", json!({"base64": png_base64(), "name": "a.png", "frame": id})).unwrap();
            if let Some(l) = label {
                app.run("object.label", json!({"label": l, "ids": [id]})).unwrap();
            }
            (app, id)
        }

        /// [`placed`], in embed mode with a grid, its load's first events gone.
        fn placed_doc(label: Option<&str>) -> (DesignApp, u64) {
            let (mut app, id) = placed(label);
            let grid = grid_of(&app);
            app.embed_begin(EmbedConfig { grid: Some(grid), ..Default::default() });
            let _ = app.embed_poll(0.0);
            (app, id)
        }

        /// The frame's bounds and its whole graphic's, as `[x, y, width, height]` on page 2
        /// (the left page of spread 1).
        fn on_page(app: &DesignApp, id: u64) -> ([f64; 4], [f64; 4]) {
            let d = &app.session.active().unwrap().doc;
            let px = d.spreads[1].pages[0].x;
            let i = d.item(ItemId(id)).unwrap();
            let r = |r: Rect| [r.x0 - px, r.y0, r.width(), r.height()];
            (r(i.bounds()), r(graphic_bounds(i).unwrap()))
        }

        fn near(a: [f64; 4], b: [f64; 4]) -> bool {
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
        }

        /// The one `ContentMoved` in `events`: (label, page, frame, content).
        fn the_content_move(events: &[EmbedEvent]) -> (&str, usize, [f64; 4], [f64; 4]) {
            let [EmbedEvent::ContentMoved { label, page, frame, content }] = events else { panic!("{events:?}") };
            (label, *page, *frame, *content)
        }

        #[test]
        fn only_an_image_frames_content_may_move_inside_it() {
            for (label, allowed) in [
                (Some("image:1"), true),
                (Some("picture:0"), true),
                (Some("table:7"), false),
                (Some("lead:6"), false),
                (Some("bubble:1"), false),
                (None, false),
            ] {
                let (mut app, id) = placed(label);
                let last = app.session.active().unwrap().doc.clone();
                app.session.execute("transform.move", &json!({"ids": [id], "dx": 10, "dy": 5, "content": true})).unwrap();
                let cur = app.session.active().unwrap().doc.clone();
                assert_eq!(structural_change(&last, &cur), if allowed { Ok(vec![]) } else { Err(()) }, "{label:?}");
                assert_eq!(content_moves(&last, &cur).len(), usize::from(allowed), "{label:?}");
            }
        }

        #[test]
        fn content_moved_inside_an_image_frame_reports_the_frame_and_the_whole_graphic() {
            let (mut app, id) = placed_doc(Some("image:1"));
            let (frame, was) = on_page(&app, id);
            app.session.execute("transform.move", &json!({"ids": [id], "dx": -20, "dy": 15, "content": true})).unwrap();
            let events = app.embed_poll(0.1);
            let (label, page, f, content) = the_content_move(&events);
            assert_eq!((label, page), ("image:1", 1));
            assert!(near(f, frame), "{f:?} vs {frame:?}");
            assert!(near(content, [was[0] - 20.0, was[1] + 15.0, was[2], was[3]]), "{content:?} vs {was:?}");
            // Kept, not snapped or undone.
            let (now_frame, now) = on_page(&app, id);
            assert!(near(now_frame, frame) && near(now, content));
            assert_eq!(app.embed_poll(0.2), []);
            // Undo is a change like any other: the graphic goes back, and says so.
            app.run("edit.undo", json!({})).unwrap();
            let events = app.embed_poll(0.3);
            assert!(near(the_content_move(&events).3, was));
        }

        #[test]
        fn a_drag_on_the_content_grabber_moves_the_image_inside_its_frame() {
            let (mut app, id) = placed_doc(Some("image:1"));
            let (frame, was) = on_page(&app, id);
            let (x, y) = {
                let d = &app.session.active().unwrap().doc;
                let c = d.item(ItemId(id)).unwrap().bounds().center();
                let r = CanvasLayout::new(d, false).page_rect(d, 1).unwrap();
                (r.x0 + (c.x - d.spreads[1].pages[0].x), r.y0 + c.y)
            };
            let v = app.view_info();
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Down, x, y), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Drag, x + 20.0, y + 15.0), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Drag, x + 40.0, y + 30.0), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Up, x + 40.0, y + 30.0), v);
            let events = app.embed_poll(0.1);
            let (label, page, f, content) = the_content_move(&events);
            assert_eq!((label, page), ("image:1", 1));
            assert!(near(f, frame), "the frame stays: {f:?} vs {frame:?}");
            // x moved by the drag (y may land a point or two off it: smart guides).
            assert!((content[0] - (was[0] + 40.0)).abs() < 0.5, "{content:?} vs {was:?}");
            assert!((content[2] - was[2]).abs() < 0.01 && (content[3] - was[3]).abs() < 0.01, "same size");
        }

        #[test]
        fn fitting_the_content_scales_it_inside_the_frame_and_is_reported() {
            let (mut app, id) = placed_doc(Some("image:1"));
            let (frame, _) = on_page(&app, id);
            // Off where any fitting would put it.
            app.session.execute("transform.move", &json!({"ids": [id], "dx": 7, "dy": 9, "content": true})).unwrap();
            let _ = the_content_move(&app.embed_poll(0.05));
            app.run("selection.set", json!({"ids": [id]})).unwrap();
            // Fill Frame Proportionally, through the command filter (Object › Fitting).
            app.run("object.fit", json!({"mode": "fillProportionally"})).unwrap();
            let events = app.embed_poll(0.1);
            let (label, _, f, c) = the_content_move(&events);
            assert_eq!(label, "image:1");
            assert!(near(f, frame));
            // It covers the frame at the graphic's own proportions (200 × 100), touching two sides.
            assert!(c[0] <= f[0] + 0.01 && c[1] <= f[1] + 0.01 && c[0] + c[2] >= f[0] + f[2] - 0.01 && c[1] + c[3] >= f[1] + f[3] - 0.01, "{c:?}");
            assert!((c[2] / c[3] - 2.0).abs() < 1e-6, "{c:?}");
            assert!((c[3] - f[3]).abs() < 0.01, "{c:?}");
            // Fit Frame to Content would resize the frame: refused.
            assert!(refused(app.run("object.fit", json!({"mode": "fitFrameToContent"}))));
        }

        #[test]
        fn content_scaled_unevenly_is_reported_as_it_is() {
            let (mut app, id) = placed_doc(Some("image:1"));
            let (frame, was) = on_page(&app, id);
            app.run("transform.set", json!({"ids": [id], "content": true, "scaleX": 150, "scaleY": 120})).unwrap();
            let events = app.embed_poll(0.1);
            let (_, _, f, c) = the_content_move(&events);
            assert!(near(f, frame));
            assert!((c[2] / c[3] - (was[2] / was[3]) * 1.5 / 1.2).abs() < 1e-6, "{c:?} vs {was:?}");
        }

        #[test]
        fn the_fitting_shortcuts_reach_the_content_but_fit_frame_to_content_doesnt() {
            let (mut app, id) = placed_doc(Some("image:1"));
            let (frame, _) = on_page(&app, id);
            app.run("selection.set", json!({"ids": [id]})).unwrap();
            // Object › Fitting › Fit Content to Frame (Cmd+Alt+E): stretched to the frame.
            app.run("fit.contentToFrame", json!({})).unwrap();
            let events = app.embed_poll(0.1);
            let (_, _, f, c) = the_content_move(&events);
            assert!(near(f, frame) && near(c, frame), "{c:?} vs {frame:?}");
            assert!(refused(app.run("fit.frameToContent", json!({}))));
            assert_eq!(app.embed_poll(0.2), []);
        }

        #[test]
        fn content_rotated_or_sheared_is_undone() {
            for change in [json!({"rotation": 10}), json!({"shear": 10})] {
                let (mut app, id) = placed_doc(Some("image:1"));
                let before = on_page(&app, id);
                let mut params = json!({"ids": [id], "content": true});
                params.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
                app.run("transform.set", params).unwrap();
                assert_ne!(on_page(&app, id), before, "{change}");
                assert_eq!(app.embed_poll(0.1), [EmbedEvent::Rejected("change")], "{change}");
                assert_eq!(on_page(&app, id), before, "{change}");
            }
        }

        #[test]
        fn content_moved_in_a_table_frame_is_still_undone() {
            let (mut app, id) = placed_doc(Some("table:7"));
            let before = on_page(&app, id);
            app.session.execute("transform.move", &json!({"ids": [id], "dx": 10, "dy": 5, "content": true})).unwrap();
            assert_ne!(on_page(&app, id), before);
            assert_eq!(app.embed_poll(0.1), [EmbedEvent::Rejected("change")]);
            assert_eq!(on_page(&app, id), before);
        }

        #[test]
        fn a_frame_resized_with_its_content_is_a_frame_move_only() {
            let (mut app, id) = placed_doc(Some("image:1"));
            let b = bounds(&app, id);
            let (from, to) = ([b.x0, b.y0, b.x1, b.y1], [b.x0, b.y0, b.x1 + 40.0, b.y1 + 30.0]);
            app.session.execute("transform.resize", &json!({"from": from, "to": to, "ids": [id], "content": true})).unwrap();
            let events = app.embed_poll(0.1);
            assert!(matches!(events.as_slice(), [EmbedEvent::FrameMoved { .. }]), "{events:?}");
            app.session.execute("transform.move", &json!({"ids": [id], "dx": 60, "dy": 0})).unwrap();
            let events = app.embed_poll(0.2);
            assert!(matches!(events.as_slice(), [EmbedEvent::FrameMoved { .. }]), "{events:?}");
        }

        #[test]
        fn a_pending_text_edit_goes_before_the_content_move() {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 1, "primaryTextFrame": true})).unwrap();
            let doc = app.session.active().unwrap().doc.clone();
            let sid = doc.settings.primary_story.unwrap();
            app.run("object.label", json!({"label": "story:main", "ids": [doc.story(sid).unwrap().frames[0].0]})).unwrap();
            app.run("text.select", json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            app.run("text.insert", json!({"text": "첫 문단\n둘째 문단"})).unwrap();
            let id = app.run("frame.create", json!({"rect": [60, 400, 260, 580], "content": "graphic"})).unwrap()["id"].as_u64().unwrap();
            app.run("file.place", json!({"base64": png_base64(), "name": "a.png", "frame": id})).unwrap();
            app.run("object.label", json!({"label": "image:1", "ids": [id]})).unwrap();
            let grid = grid_of(&app);
            app.embed_begin(EmbedConfig { grid: Some(grid), ..Default::default() });
            let _ = app.embed_poll(0.0);
            app.run("text.select", json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            app.run("text.insert", json!({"text": "고친 "})).unwrap();
            assert_eq!(app.embed_poll(0.1), [], "the caret is still in its paragraph");
            app.session.execute("transform.move", &json!({"ids": [id], "dx": 5, "dy": 5, "content": true})).unwrap();
            let events = app.embed_poll(0.2);
            let [EmbedEvent::TextEdited { story, paragraph: 0, text, cell: None }, EmbedEvent::ContentMoved { label, page: 0, .. }] =
                events.as_slice()
            else {
                panic!("{events:?}")
            };
            assert_eq!((story.as_str(), text.as_str(), label.as_str()), ("main", "고친 첫 문단", "image:1"));
            assert_eq!(app.embed_poll(2.0), [], "sent once");
        }

        #[test]
        fn reflow_is_allowed_both_ways() {
            let (mut app, story) = text_doc();
            let spreads = |app: &DesignApp| app.session.active().unwrap().doc.spreads.len();
            let n = spreads(&app);
            app.run("text.select", json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
            app.run("text.insert", json!({"text": "말이 이어지고 지면이 빠르게 찬다. ".repeat(300)})).unwrap();
            let caret = app.session.active().unwrap().selection.text;
            let grown = spreads(&app);
            assert!(grown > n);
            let events = app.embed_poll(0.0);
            assert!(events.contains(&EmbedEvent::Spreads(grown)), "{events:?}");
            assert!(!events.iter().any(|e| matches!(e, EmbedEvent::Rejected(_))), "{events:?}");
            assert_eq!(app.session.active().unwrap().selection.text, caret, "the caret stays");
            let doc = app.session.active().unwrap().doc.clone();
            let frames = &doc.story(designcraft_doc::StoryId(story)).unwrap().frames;
            assert!(frames.len() > 1 && frames.iter().all(|f| locked(&app, f.0)), "the new frames are locked");
            // Typing on keeps the frames (no Rejected, and nothing to lock again).
            app.run("text.insert", json!({"text": "더"})).unwrap();
            assert!(!app.embed_poll(0.1).iter().any(|e| matches!(e, EmbedEvent::Rejected(_))));
            // Delete the text again: the pages go.
            let end = paragraphs(&app, story)[0].len();
            app.run("text.select", json!({"story": story, "anchor": 0, "focus": end})).unwrap();
            app.run("text.delete", json!({})).unwrap();
            assert_eq!(spreads(&app), n);
            let events = app.embed_poll(0.2);
            assert!(events.contains(&EmbedEvent::Spreads(n)), "{events:?}");
            assert!(!events.iter().any(|e| matches!(e, EmbedEvent::Rejected(_))), "{events:?}");
        }

        #[test]
        fn a_drop_on_the_next_page_snaps_back() {
            let (mut app, id) = frame_doc();
            let (page_x, width) = {
                let p = &app.session.active().unwrap().doc.spreads[1].pages[0];
                (p.x, p.width)
            };
            app.session.execute("transform.move", &json!({"ids": [id], "dx": width, "dy": 0})).unwrap();
            assert_eq!(app.session.active().unwrap().doc.page_of_item(designcraft_doc::ItemId(id)), Some(2));
            let events = app.embed_poll(0.0);
            let [EmbedEvent::FrameMoved { placement, .. }] = events.as_slice() else { panic!("{events:?}") };
            let area = grid_of(&app).area(1).unwrap();
            assert!(placement.rect[0] >= area[0] && placement.rect[2] <= area[2] + 0.01, "{placement:?}");
            assert_eq!(app.session.active().unwrap().doc.page_of_item(designcraft_doc::ItemId(id)), Some(1));
            let b = bounds(&app, id);
            assert!(close([b.x0 - page_x, b.y0, b.x1 - page_x, b.y1], placement.rect));
        }

        #[test]
        fn a_table_cell_edit_names_its_table_and_cell() {
            let (mut app, story) = text_doc();
            let end = "첫 문단".len();
            app.run("text.select", json!({"story": story, "anchor": end, "focus": end})).unwrap();
            app.session.execute_trusted("table.insert", &json!({"rows": 2, "cols": 2})).unwrap();
            // Accept the table as the document's (as the host's would be).
            let doc = app.session.active().unwrap().doc.clone();
            if let Some(e) = app.embed.as_mut() {
                e.last_doc = Some(doc.clone());
            }
            let s = doc.story(designcraft_doc::StoryId(story)).unwrap();
            let (&tid, _) = s.tables.iter().next().unwrap();
            let cell = designcraft_doc::CellAddr { table: tid, row: 1, col: 0 };
            let sel = designcraft_doc::TextSel { story: designcraft_doc::StoryId(story), anchor: 0, focus: 0, frame: None, cell: Some(cell) };
            app.session.active_mut().unwrap().selection.text = Some(sel);
            app.run("text.insert", json!({"text": "칸"})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![]);
            assert_eq!(
                app.embed_poll(1.5),
                vec![EmbedEvent::TextEdited { story: "main".into(), paragraph: 0, text: "칸".into(), cell: Some((0, 1, 0)) }]
            );
        }

        // ---- studio mode ----

        const STUDIO_DOCS: [(&str, bool); 2] = [("본문", true), ("표지", false)];

        fn studio_config() -> EmbedConfig {
            EmbedConfig {
                mode: EmbedMode::Studio,
                documents: STUDIO_DOCS.iter().map(|(n, e)| DocConfig { name: n.to_string(), editable: *e }).collect(),
                ..Default::default()
            }
        }

        struct Studio {
            app: DesignApp,
            /// 본문's primary story, an `image:1` frame, and an auto-sizing Body frame.
            main: u64,
            image: u64,
            auto: u64,
            /// 표지's frame.
            cover: u64,
        }

        /// Two documents as studio tabs, 본문 (editable, active) and 표지 (not editable), each with
        /// a paragraph style Body (10 pt) its text is in. 본문's primary frame (`story:main`) holds `text`.
        fn studio_with(text: &str) -> Studio {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 1, "primaryTextFrame": true})).unwrap();
            app.run("style.paragraph.create", json!({"name": "Body", "chars": {"size": 10}})).unwrap();
            let doc = app.session.active().unwrap().doc.clone();
            let sid = doc.settings.primary_story.unwrap();
            let frame = doc.story(sid).unwrap().frames[0];
            app.run("object.label", json!({"label": "story:main", "ids": [frame.0]})).unwrap();
            app.run("text.select", json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            app.run("text.insert", json!({"text": text})).unwrap();
            app.run("selection.set", json!({"ids": [frame.0]})).unwrap();
            app.run("style.paragraph.apply", json!({"name": "Body"})).unwrap();
            let image = app.run("frame.create", json!({"rect": [40, 500, 200, 600], "content": "graphic"})).unwrap()["id"].as_u64().unwrap();
            app.run("object.label", json!({"label": "image:1", "ids": [image]})).unwrap();
            let auto = app.run("frame.create", json!({"rect": [300, 500, 500, 520], "content": "text", "text": "자라는 글상자"})).unwrap()["id"]
                .as_u64()
                .unwrap();
            app.run("selection.set", json!({"ids": [auto]})).unwrap();
            app.run("style.paragraph.apply", json!({"name": "Body"})).unwrap();
            app.run("object.textFrameOptions", json!({"ids": [auto], "autoSize": "heightOnly"})).unwrap();
            app.run("file.new", json!({"pages": 1})).unwrap();
            app.run("style.paragraph.create", json!({"name": "Body", "chars": {"size": 10}})).unwrap();
            let cover =
                app.run("frame.create", json!({"rect": [40, 40, 300, 200], "content": "text", "text": "표지 제목"})).unwrap()["id"].as_u64().unwrap();
            app.run("selection.set", json!({"ids": [cover]})).unwrap();
            app.run("style.paragraph.apply", json!({"name": "Body"})).unwrap();
            app.run("file.activate", json!({"index": 0})).unwrap();
            app.embed_begin(studio_config());
            Studio { app, main: sid.0, image, auto, cover }
        }

        fn studio() -> Studio {
            studio_with("첫 문단\n둘째 문단")
        }

        fn body(app: &DesignApp) -> Value {
            paragraph_styles(&app.session.active().unwrap().doc)["Body"].clone()
        }

        fn locked_in(app: &mut DesignApp, index: usize, id: u64) -> bool {
            let before = app.session.active_index();
            app.session.set_active(index);
            let l = locked(app, id);
            app.session.set_active(before.unwrap());
            l
        }

        fn rejected(events: &[EmbedEvent]) -> bool {
            events.iter().any(|e| matches!(e, EmbedEvent::Rejected(_)))
        }

        #[test]
        fn studio_keeps_the_chrome_and_locks_every_item_in_every_document() {
            let Studio { mut app, image, auto, cover, .. } = studio();
            let d = crate::UiState::default();
            assert_eq!((app.ui.rulers, app.ui.frame_edges, app.ui.guides, app.ui.task_bar), (d.rulers, d.frame_edges, d.guides, d.task_bar));
            assert!(app.ui.rulers && app.ui.frame_edges && app.ui.hidden_panels == 0);
            assert_eq!(app.session.tool_id(), "selection");
            let f = app.session.command_filter.unwrap();
            assert!(!f("text.insert", &json!({"text": "x"})));
            assert!(f("style.paragraph.edit", &json!({"name": "Body", "chars": {"size": 12}})));
            assert!(locked_in(&mut app, 0, image), "labelled frames are locked too");
            assert!(locked_in(&mut app, 0, auto));
            assert!(locked_in(&mut app, 1, cover), "every document's");
            for st in app.session.documents() {
                assert!(st.history.undo.is_empty() && st.history.redo.is_empty());
            }
            assert_eq!(app.session.active_index(), Some(0), "본문 stays active");
        }

        #[test]
        fn studio_brings_back_the_chrome_a_proofread_load_hid() {
            let (mut app, ..) = embedded();
            assert!(app.ui.rulers && !app.ui.frame_edges && !app.ui.guides);
            app.embed_begin(EmbedConfig { mode: EmbedMode::Studio, ..Default::default() });
            assert!(app.ui.rulers && app.ui.frame_edges && app.ui.guides && app.ui.task_bar && app.ui.hidden_panels == 0);
        }

        /// Each open document's file bytes, as the host would serve them, with its tab's name.
        fn served(app: &mut DesignApp) -> Vec<(String, Vec<u8>)> {
            let titles: Vec<String> = app.session.documents().iter().map(|d| d.title()).collect();
            (0..titles.len())
                .map(|i| {
                    app.session.set_active(i);
                    let bytes = designcraft_engine::cmd::to_bytes(&app.session.active().unwrap().doc).unwrap();
                    (titles[i].clone(), bytes)
                })
                .collect()
        }

        #[test]
        fn the_user_cant_close_or_open_a_studio_tab() {
            let Studio { mut app, .. } = studio();
            let bytes = designcraft_engine::cmd::to_bytes(&app.session.active().unwrap().doc).unwrap();
            assert!(refused(app.run("file.close", json!({"index": 1}))));
            crate::menus::close_document(&mut app, Some(1));
            let b64 = designcraft_engine::cmd::base64_encode(&bytes);
            assert!(refused(app.run("file.openBytes", json!({"name": "x", "base64": b64}))));
            assert_eq!(app.session.documents().len(), 2);
            assert!(app.run("file.activate", json!({"index": 1})).is_ok(), "switching tabs stays");
        }

        #[test]
        fn a_studio_load_opens_each_document_as_a_tab_and_starts_over_when_sent_again() {
            let Studio { mut app, .. } = studio();
            let docs = served(&mut app);
            let counts = app.studio_load(&docs, studio_config()).unwrap();
            assert_eq!(counts, vec![1, 1]);
            assert_eq!(app.session.documents().len(), 2, "the old tabs closed");
            assert_eq!(app.session.active_index(), Some(0), "the first is active");
            assert!(app.embed.as_ref().is_some_and(Embed::studio));
            assert!(app.studio_active_editable());
            app.run("file.activate", json!({"index": 1})).unwrap();
            assert!(!app.studio_active_editable(), "표지 isn't editable");
            assert!(refused(app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 12}}))));
            // Sent again (after a save), it closes everything and opens what it's given.
            let counts = app.studio_load(&docs[..1], studio_config()).unwrap();
            assert_eq!(counts, vec![1]);
            assert_eq!(app.session.documents().len(), 1);
            assert!(app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 12}})).is_ok());
            let events = app.embed_poll(0.0);
            assert!(events.iter().any(|e| matches!(e, EmbedEvent::StyleChanged { document, name, .. } if document == "본문" && name == "Body")));
        }

        #[test]
        fn a_studio_load_names_its_tabs_as_the_host_does_and_leaves_them_unmodified() {
            let Studio { mut app, .. } = studio();
            let docs: Vec<(String, Vec<u8>)> = served(&mut app).into_iter().map(|(_, b)| ("inner".to_string(), b)).collect();
            app.studio_load(&docs, studio_config()).unwrap();
            let tabs: Vec<(String, bool)> = app.session.documents().iter().map(|d| (d.title(), d.is_dirty())).collect();
            assert_eq!(tabs, vec![("본문".to_string(), false), ("표지".to_string(), false)], "locking every item isn't a change");
            // A document the config doesn't name keeps the name it was fetched under.
            let mut config = studio_config();
            config.documents.truncate(1);
            app.studio_load(&docs, config).unwrap();
            let titles: Vec<String> = app.session.documents().iter().map(|d| d.title()).collect();
            assert_eq!(titles, vec!["본문".to_string(), "inner".to_string()]);
            // A style edit is.
            app.session.set_active(0);
            app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 12}})).unwrap();
            assert!(app.session.active().unwrap().is_dirty());
        }

        #[test]
        fn a_studio_load_and_its_interface_run_nothing_studio_refuses() {
            let Studio { mut app, .. } = studio();
            let docs = served(&mut app);
            app.studio_load(&docs, studio_config()).unwrap();
            assert!(!app.ui.status.contains("not available"), "{}", app.ui.status);
            let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1440.0, 900.0)).build_ui_state(
                |ui, app: &mut DesignApp| {
                    let ctx = ui.ctx().clone();
                    app.logic(&ctx);
                    app.ui(ui);
                    let _ = app.embed_poll(0.0);
                },
                app,
            );
            h.run_steps(6);
            h.state_mut().run("file.activate", json!({"index": 1})).unwrap();
            h.run_steps(4);
            assert!(!h.state().ui.status.contains("not available"), "{}", h.state().ui.status);
        }

        #[test]
        fn a_studio_load_after_the_proofread_start_runs_the_queries_on_open() {
            // The web app begins as 교정/교열 before any load; studio's first load must not
            // run the documents' opening under 교정/교열's filter (font.list refused).
            let Studio { mut app, .. } = studio();
            let docs = served(&mut app);
            app.embed_begin(EmbedConfig::default());
            app.ui.status.clear();
            app.studio_load(&docs, studio_config()).unwrap();
            assert!(!app.ui.status.contains("not available"), "{}", app.ui.status);
        }

        #[test]
        fn a_studio_load_that_cant_open_a_document_fails() {
            let Studio { mut app, .. } = studio();
            assert!(app.studio_load(&[("bad".into(), b"not a document".to_vec())], studio_config()).is_err());
            assert!(app.studio_load(&[], studio_config()).is_err());
        }

        #[test]
        fn studio_tools_are_selection_hand_and_zoom_only() {
            let Studio { mut app, .. } = studio();
            assert!(refused(app.run("tool.select", json!({"tool": "type"}))));
            assert!(app.run("tool.select", json!({"tool": "hand"})).is_ok());
            app.session.set_tool("type");
            app.embed_enforce();
            assert_eq!(app.session.tool_id(), "selection");
        }

        #[test]
        fn a_style_edit_is_reported_against_the_loaded_definition() {
            let Studio { mut app, .. } = studio();
            let loaded = body(&app);
            app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 13}})).unwrap();
            let events = app.embed_poll(0.0);
            let [EmbedEvent::StyleChanged { document, name, before, after }] = events.as_slice() else { panic!("{events:?}") };
            assert_eq!((document.as_str(), name.as_str()), ("본문", "Body"));
            assert_eq!(before, &loaded);
            assert_eq!(after["chars"]["size"], 13.0);
            assert_eq!(app.embed_poll(0.1), vec![], "reported once");
            // A second edit keeps the loaded definition as `before`.
            app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 14}})).unwrap();
            let events = app.embed_poll(0.2);
            let [EmbedEvent::StyleChanged { before, after, .. }] = events.as_slice() else { panic!("{events:?}") };
            assert_eq!(before, &loaded);
            assert_eq!(after["chars"]["size"], 14.0);
            // Undoing back to the original reports after == before.
            app.run("edit.undo", json!({})).unwrap();
            app.run("edit.undo", json!({})).unwrap();
            let events = app.embed_poll(0.3);
            let [EmbedEvent::StyleChanged { before, after, .. }] = events.as_slice() else { panic!("{events:?}") };
            assert_eq!(before, after);
        }

        #[test]
        fn the_cover_refuses_a_style_edit_before_it_commits() {
            let Studio { mut app, .. } = studio();
            app.run("file.activate", json!({"index": 1})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![]);
            let loaded = body(&app);
            assert!(refused(app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 13}}))));
            assert_eq!(body(&app), loaded);
        }

        #[test]
        fn a_style_change_in_the_cover_is_undone() {
            let Studio { mut app, .. } = studio();
            let main_doc = app.session.active().unwrap().doc.clone();
            app.run("file.activate", json!({"index": 1})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![]);
            let loaded = body(&app);
            app.session.execute_trusted("style.paragraph.edit", &json!({"name": "Body", "chars": {"size": 13}})).unwrap();
            assert_eq!(app.embed_poll(0.1), vec![EmbedEvent::Rejected("change")]);
            assert_eq!(body(&app), loaded);
            assert!(Arc::ptr_eq(&app.session.documents()[0].doc, &main_doc), "본문 untouched");
        }

        #[test]
        fn typing_is_refused_in_studio() {
            let Studio { mut app, main, .. } = studio();
            assert!(refused(app.run("text.select", json!({"story": main, "anchor": 0, "focus": 0}))));
            assert!(refused(app.run("text.insert", json!({"text": "x"}))));
            assert!(app.session.execute("text.insert", &json!({"text": "x"})).is_err_and(|e| e.to_string().contains("not available here")));
        }

        #[test]
        fn a_frame_move_is_undone_in_studio() {
            let Studio { mut app, image, .. } = studio();
            let was = bounds(&app, image);
            app.session.execute_trusted("object.unlockAll", &json!({})).unwrap();
            app.session.execute_trusted("transform.move", &json!({"ids": [image], "dx": 30, "dy": 30})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![EmbedEvent::Rejected("change")]);
            assert_eq!(bounds(&app, image), was);
            assert!(locked(&app, image));
        }

        #[test]
        fn a_tab_switch_is_not_a_change() {
            let Studio { mut app, .. } = studio();
            let (main_doc, cover_doc) = (app.session.documents()[0].doc.clone(), app.session.documents()[1].doc.clone());
            app.run("file.activate", json!({"index": 1})).unwrap();
            assert!(!rejected(&app.embed_poll(0.0)));
            app.run("file.activate", json!({"index": 0})).unwrap();
            assert!(!rejected(&app.embed_poll(0.1)));
            assert!(Arc::ptr_eq(&app.session.documents()[0].doc, &main_doc));
            assert!(Arc::ptr_eq(&app.session.documents()[1].doc, &cover_doc));
        }

        #[test]
        fn a_size_edit_that_grows_a_frame_is_kept() {
            let Studio { mut app, auto, .. } = studio();
            let was = bounds(&app, auto);
            app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 40}})).unwrap();
            let grown = bounds(&app, auto);
            assert!(grown.y1 - grown.y0 > was.y1 - was.y0 + 1.0, "{was:?} → {grown:?}");
            let events = app.embed_poll(0.0);
            assert!(!rejected(&events), "{events:?}");
            assert!(events.iter().any(|e| matches!(e, EmbedEvent::StyleChanged { .. })), "{events:?}");
            assert_eq!(bounds(&app, auto), grown);
        }

        #[test]
        fn a_size_edit_that_reflows_onto_new_pages_is_kept_and_locked() {
            let Studio { mut app, main, .. } = studio_with(&"말이 이어지고 지면이 빠르게 찬다. ".repeat(60));
            let spreads = |app: &DesignApp| app.session.active().unwrap().doc.spreads.len();
            let n = spreads(&app);
            app.run("style.paragraph.edit", json!({"name": "Body", "chars": {"size": 36}})).unwrap();
            let grown = spreads(&app);
            assert!(grown > n, "{n} → {grown}");
            let events = app.embed_poll(0.0);
            assert!(!rejected(&events), "{events:?}");
            assert!(events.contains(&EmbedEvent::Spreads(grown)), "{events:?}");
            let doc = app.session.active().unwrap().doc.clone();
            let frames = &doc.story(designcraft_doc::StoryId(main)).unwrap().frames;
            assert!(frames.len() > 1 && frames.iter().all(|f| locked(&app, f.0)), "the new frames are locked");
        }

        #[test]
        fn a_swatch_or_character_style_change_is_undone() {
            let Studio { mut app, .. } = studio();
            let swatches = app.session.active().unwrap().doc.swatches.len();
            app.session.execute_trusted("swatch.create", &json!({"name": "Brand", "color": "#654321"})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![EmbedEvent::Rejected("change")]);
            assert_eq!(app.session.active().unwrap().doc.swatches.len(), swatches);
            let chars = app.session.active().unwrap().doc.styles.character.len();
            app.session.execute_trusted("style.character.create", &json!({"name": "Emphasis", "chars": {"underline": true}})).unwrap();
            assert_eq!(app.embed_poll(0.1), vec![EmbedEvent::Rejected("change")]);
            assert_eq!(app.session.active().unwrap().doc.styles.character.len(), chars);
        }

        #[test]
        fn studio_ui_allows_view_toggles_but_not_app_or_file_ids() {
            let Studio { mut app, .. } = studio();
            assert!(app.run("view.rulers", json!({})).is_ok());
            assert!(!app.ui.rulers);
            assert!(refused(app.run("app.loadParagraphStyles", json!({}))));
            assert!(refused(app.run("file.new", json!({}))));
            assert!(refused(app.run("view.screenMode", json!({"mode": "preview"}))));
        }

        #[test]
        fn chrome_is_off() {
            let (app, ..) = embedded();
            assert!(app.ui.rulers, "the rulers are the exception");
            assert!(!app.ui.frame_edges && !app.ui.guides && !app.ui.baseline_grid && !app.ui.task_bar);
            assert_eq!(app.ui.hidden_panels, 1);
            assert!(app.embed.is_some());
        }

        #[test]
        fn only_the_type_and_selection_tools() {
            let (mut app, ..) = embedded();
            assert_eq!(app.session.tool_id(), "selection");
            assert!(refused(app.run("tool.select", json!({"tool": "directSelection"}))));
            assert!(app.run("tool.select", json!({"tool": "type"})).is_ok());
            assert_eq!(app.session.tool_id(), "type");
            app.session.set_tool("pen");
            app.embed_enforce();
            assert_eq!(app.session.tool_id(), "selection");
        }

        #[test]
        fn formatting_is_refused_view_and_text_are_not() {
            let (mut app, _, story, _) = embedded();
            assert!(refused(app.run("type.bold", json!({}))));
            assert!(refused(app.run("view.rulers", json!({}))));
            assert!(app.ui.rulers, "the rulers stay");
            assert!(refused(app.run("app.preferences", json!({}))));
            assert!(!refused(app.run("view.fitSpread", json!({}))));
            // Text typed into a locked frame's story, and undone.
            app.run("text.select", json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
            app.run("text.insert", json!({"text": "새 "})).unwrap();
            let text =
                |app: &mut DesignApp| app.session.execute("story.get", &json!({"story": story})).unwrap()["text"].as_str().unwrap().to_string();
            assert_eq!(text(&mut app), "새 본문");
            app.run("edit.undo", json!({})).unwrap();
            assert_eq!(text(&mut app), "본문");
        }

        #[test]
        fn the_engine_refuses_formatting_from_every_caller() {
            let (mut app, body, ..) = embedded();
            assert!(app.session.execute("type.bold", &json!({})).is_err_and(|e| e.to_string().contains("not available here")));
            app.session.execute_trusted("object.unlockAll", &json!({})).unwrap();
            assert!(!locked(&app, body));
        }

        #[test]
        fn unlabelled_frames_are_locked_for_good() {
            let (mut app, body, _, image) = embedded();
            assert!(locked(&app, body));
            assert!(!locked(&app, image));
            let _ = app.run("edit.undo", json!({}));
            assert!(locked(&app, body), "the lock isn't undoable");
        }

        #[test]
        fn a_type_tool_drag_draws_no_frame() {
            let (mut app, ..) = embedded();
            app.run("tool.select", json!({"tool": "type"})).unwrap();
            let count = |app: &DesignApp| app.session.active().unwrap().doc.spreads.iter().map(|s| s.items.len()).sum::<usize>();
            let before = count(&app);
            let (x, y) = {
                let d = &app.session.active().unwrap().doc;
                let r = CanvasLayout::new(d, false).page_rect(d, 0).unwrap();
                (r.x0 + 340.0, r.y0 + 450.0)
            };
            let v = app.view_info();
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Down, x, y), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Drag, x + 120.0, y + 90.0), v);
            let _ = app.session.pointer(&PointerEvent::new(PointerKind::Up, x + 120.0, y + 90.0), v);
            assert_eq!(count(&app), before);
            assert!(app.session.active().unwrap().interaction.is_none());
        }

        // ---- studio without chrome (`chrome: false`) ----

        fn bare_config() -> EmbedConfig {
            EmbedConfig { chrome: false, ..studio_config() }
        }

        /// A studio without chrome over one document, 본문: its primary frame holds "첫 문단" in
        /// Body and "둘째 문단" in Lead; a frame holds just a 1 × 1 table whose cell's "칸" is in
        /// Cell; the parent page's running head "머리글" (Head) shows above the primary frame.
        /// Returns (app, the primary frame, the table's frame, the head's frame).
        fn bare_studio() -> (DesignApp, u64, u64, u64) {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 1, "primaryTextFrame": true})).unwrap();
            for name in ["Body", "Lead", "Cell", "Head"] {
                app.run("style.paragraph.create", json!({"name": name, "chars": {"size": 10}})).unwrap();
            }
            let doc = app.session.active().unwrap().doc.clone();
            let sid = doc.settings.primary_story.unwrap();
            let frame = doc.story(sid).unwrap().frames[0];
            app.run("text.select", json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            app.run("text.insert", json!({"text": "첫 문단\n둘째 문단"})).unwrap();
            app.run("text.select", json!({"story": sid.0, "anchor": 0, "focus": 0})).unwrap();
            app.run("style.paragraph.apply", json!({"name": "Body"})).unwrap();
            let end = "첫 문단\n둘째 문단".len();
            app.run("text.select", json!({"story": sid.0, "anchor": end, "focus": end})).unwrap();
            app.run("style.paragraph.apply", json!({"name": "Lead"})).unwrap();
            // The table, alone in its frame (below the primary frame's text, over its empty part).
            let b = bounds(&app, frame.0);
            let table = app.run("frame.create", json!({"rect": [b.x0, b.y1 - 120.0, b.x0 + 200.0, b.y1 - 20.0], "content": "text"})).unwrap();
            let tsid = table["story"].as_u64().unwrap();
            app.run("text.select", json!({"story": tsid, "anchor": 0, "focus": 0})).unwrap();
            app.run("table.insert", json!({"rows": 1, "cols": 1})).unwrap();
            let doc = app.session.active().unwrap().doc.clone();
            let (&tid, _) = doc.story(designcraft_doc::StoryId(tsid)).unwrap().tables.iter().next().unwrap();
            let cell = designcraft_doc::CellAddr { table: tid, row: 0, col: 0 };
            let sel = designcraft_doc::TextSel { story: designcraft_doc::StoryId(tsid), anchor: 0, focus: 0, frame: None, cell: Some(cell) };
            app.session.active_mut().unwrap().selection.text = Some(sel);
            app.run("text.insert", json!({"text": "칸"})).unwrap();
            app.run("style.paragraph.apply", json!({"name": "Cell"})).unwrap();
            // The running head, on the parent page document page 1 shows.
            let px = doc.parents[0].pages.last().unwrap().x;
            let head = app
                .run("frame.create", json!({"spread": {"kind": "parent", "index": 0}, "rect": [px + b.x0 - doc.spreads[0].pages[0].x, b.y0 - 30.0, px + b.x0 - doc.spreads[0].pages[0].x + 200.0, b.y0 - 6.0], "content": "text", "text": "머리글"}))
                .unwrap();
            app.run("text.select", json!({"story": head["story"], "anchor": 0, "focus": 0})).unwrap();
            app.run("style.paragraph.apply", json!({"name": "Head"})).unwrap();
            app.run("selection.set", json!({"ids": []})).unwrap();
            app.embed_begin(bare_config());
            (app, frame.0, table["id"].as_u64().unwrap(), head["id"].as_u64().unwrap())
        }

        /// The canvas point of a point on 본문's first spread.
        fn on_canvas(app: &DesignApp, x: f64, y: f64) -> designcraft_geom::Point {
            let d = &app.session.active().unwrap().doc;
            CanvasLayout::new(d, false).xf(SpreadRef::Doc(0)) * designcraft_geom::Point::new(x, y)
        }

        #[test]
        fn a_click_in_body_text_names_its_paragraphs_style_though_every_item_is_locked() {
            let (app, frame, ..) = bare_studio();
            assert!(locked(&app, frame));
            let b = bounds(&app, frame);
            assert_eq!(app.embed_paragraph_at(on_canvas(&app, b.x0 + 4.0, b.y0 + 4.0)).as_deref(), Some("Body"));
            // Past the text's end, in the same frame: the last paragraph.
            assert_eq!(app.embed_paragraph_at(on_canvas(&app, b.x1 - 4.0, b.y0 + 200.0)).as_deref(), Some("Lead"));
        }

        #[test]
        fn a_click_in_a_table_cell_names_the_cells_paragraph_style() {
            let (app, _, table, _) = bare_studio();
            let t = bounds(&app, table);
            assert_eq!(app.embed_paragraph_at(on_canvas(&app, t.x0 + 6.0, t.y0 + 4.0)).as_deref(), Some("Cell"));
        }

        #[test]
        fn a_click_on_a_running_head_from_the_parent_page_names_its_style() {
            let (app, frame, _, head) = bare_studio();
            let doc = app.session.active().unwrap().doc.clone();
            assert!(doc.spreads[0].items.iter().all(|i| i.id.0 != head), "the head is the parent page's");
            let b = bounds(&app, frame);
            assert_eq!(app.embed_paragraph_at(on_canvas(&app, b.x0 + 6.0, b.y0 - 18.0)).as_deref(), Some("Head"));
        }

        #[test]
        fn a_click_where_there_is_no_text_names_nothing() {
            let (app, frame, ..) = bare_studio();
            let b = bounds(&app, frame);
            assert_eq!(app.embed_paragraph_at(on_canvas(&app, b.x1 + 400.0, b.y0 + 4.0)), None);
        }

        #[test]
        fn a_pick_reports_paragraph_selected_and_changes_nothing() {
            let (mut app, frame, ..) = bare_studio();
            let _ = app.embed_poll(0.0);
            let (doc, sel) = {
                let st = app.session.active().unwrap();
                (st.doc.clone(), st.selection.clone())
            };
            let b = bounds(&app, frame);
            app.embed_pick_paragraph(on_canvas(&app, b.x0 + 4.0, b.y0 + 4.0));
            app.embed_pick_paragraph(on_canvas(&app, b.x1 + 400.0, b.y0));
            assert_eq!(
                app.embed_poll(0.0),
                vec![
                    EmbedEvent::ParagraphSelected { document: "본문".into(), name: Some("Body".into()) },
                    EmbedEvent::ParagraphSelected { document: "본문".into(), name: None },
                ]
            );
            let st = app.session.active().unwrap();
            assert!(Arc::ptr_eq(&st.doc, &doc) && st.selection == sel);
            assert_eq!(app.embed_poll(0.0), vec![], "sent once");
        }

        #[test]
        fn with_chrome_a_pick_reports_nothing() {
            let Studio { mut app, .. } = studio();
            let _ = app.embed_poll(0.0);
            app.embed_pick_paragraph(on_canvas(&app, 60.0, 60.0));
            assert_eq!(app.embed_poll(0.0), vec![]);
        }

        #[test]
        fn without_chrome_the_studio_keeps_the_chrome_hidden_and_refuses_bringing_it_back() {
            let (mut app, ..) = embedded();
            let Studio { app: mut studio_app, .. } = studio();
            let docs = served(&mut studio_app);
            app.studio_load(&docs, bare_config()).unwrap();
            assert!(app.embed.as_ref().is_some_and(Embed::studio_bare));
            assert!(app.ui.rulers, "the rulers are the exception");
            assert!(!app.ui.frame_edges && !app.ui.guides && !app.ui.baseline_grid && !app.ui.task_bar);
            assert_eq!(app.ui.hidden_panels, 1);
            for id in ["view.rulers", "view.frameEdges", "panel.show", "window.panel"] {
                assert!(refused(app.run(id, json!({}))), "{id}");
            }
            assert!(app.ui.rulers && app.ui.hidden_panels == 1);
            app.run("view.fitSpread", json!({})).unwrap();
            assert_eq!(app.session.tool_id(), "selection");
            assert!(app.run("tool.select", json!({"tool": "hand"})).is_ok());
            assert!(refused(app.run("tool.select", json!({"tool": "type"}))));
            // A load with the chrome brings it back.
            app.studio_load(&docs, studio_config()).unwrap();
            assert!(app.ui.rulers && app.ui.hidden_panels == 0);
        }

        // ---- rulers in the chromeless embeds: display-only, millimetres from each page ----

        /// A facing document of three pages (spread 1 holds pages 2 and 3) in picas from the
        /// spread with a zero point moved off the corner, the way a file may come.
        fn ruled_doc(app: &mut DesignApp) {
            app.run("file.new", json!({"pages": 3, "facingPages": true})).unwrap();
            app.run("document.preferences", json!({"horizontalUnits": "picas", "verticalUnits": "inches", "rulerOrigin": "spread"})).unwrap();
            app.run("view.zeroPoint", json!({"at": [30, 20]})).unwrap();
            assert_ne!(app.session.active().unwrap().doc.settings.zero_point, [0.0, 0.0]);
        }

        fn proofread_ruled() -> DesignApp {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            ruled_doc(&mut app);
            app.embed_begin(EmbedConfig::default());
            app
        }

        fn bare_studio_ruled() -> DesignApp {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            ruled_doc(&mut app);
            app.embed_begin(EmbedConfig { documents: vec![DocConfig { name: "본문".into(), editable: true }], ..bare_config() });
            app
        }

        fn assert_mm_from_each_page(app: &DesignApp) {
            for st in app.session.documents() {
                let s = &st.doc.settings;
                assert_eq!((s.horizontal_units, s.vertical_units), (designcraft_geom::Unit::Millimeters, designcraft_geom::Unit::Millimeters));
                assert_eq!(s.ruler_origin, designcraft_doc::RulerOrigin::Page);
                assert_eq!(s.zero_point, [0.0, 0.0]);
                assert!(st.history.undo.is_empty() && st.history.redo.is_empty(), "no undo entry");
                assert!(!st.is_dirty(), "no unsaved change");
                assert_eq!(st.revision, st.saved_revision);
                // The facing spread: the right page's ruler starts at its own corner.
                let pieces = st.doc.ruler_pieces(SpreadRef::Doc(1));
                let pages = &st.doc.spreads[1].pages;
                assert_eq!(pieces.len(), 2, "{pieces:?}");
                let mut xs: Vec<f64> = pages.iter().map(|p| p.x).collect();
                xs.sort_by(f64::total_cmp);
                assert_eq!(pieces.iter().map(|p| p.2.x).collect::<Vec<_>>(), xs);
            }
        }

        #[test]
        fn a_proofread_load_measures_each_page_in_millimetres_from_its_corner() {
            let mut app = proofread_ruled();
            assert_mm_from_each_page(&app);
            assert_eq!(
                app.embed.as_ref().and_then(|e| e.last_doc.as_ref()).map(|d| d.settings.ruler_origin),
                Some(designcraft_doc::RulerOrigin::Page)
            );
            assert!(!rejected(&app.embed_poll(0.0)));
        }

        #[test]
        fn a_bare_studio_load_measures_each_page_in_millimetres_and_reports_no_change() {
            let mut app = bare_studio_ruled();
            assert_mm_from_each_page(&app);
            let doc = app.session.active().unwrap().doc.clone();
            let events = app.embed_poll(0.0);
            assert!(!rejected(&events), "{events:?}");
            assert!(Arc::ptr_eq(&app.session.active().unwrap().doc, &doc), "not reverted");
            assert!(!rejected(&app.embed_poll(0.1)));
            assert_mm_from_each_page(&app);
        }

        #[test]
        fn with_chrome_the_studio_keeps_the_files_units_and_origin() {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            ruled_doc(&mut app);
            let before = app.session.active().unwrap().doc.settings.clone();
            app.embed_begin(EmbedConfig { documents: vec![DocConfig { name: "본문".into(), editable: true }], ..studio_config() });
            assert_eq!(app.session.active().unwrap().doc.settings, before);
            assert!(app.run("view.zeroPoint", json!({"reset": true})).is_ok(), "the ruler commands still run");
        }

        #[test]
        fn the_full_editor_keeps_the_files_units_and_origin() {
            let mut app = DesignApp::new(Session::new(), Services::default());
            ruled_doc(&mut app);
            let s = &app.session.active().unwrap().doc.settings;
            assert_eq!((s.horizontal_units, s.ruler_origin), (designcraft_geom::Unit::Picas, designcraft_doc::RulerOrigin::Spread));
        }

        #[test]
        fn the_chromeless_embeds_refuse_every_ruler_command() {
            for mut app in [proofread_ruled(), bare_studio_ruled()] {
                let doc = app.session.active().unwrap().doc.clone();
                for (id, params) in [
                    ("view.zeroPoint", json!({"at": [10, 10]})),
                    ("view.zeroPoint", json!({"reset": true})),
                    ("view.lockZeroPoint", json!({"on": true})),
                    ("view.rulers", json!({})),
                    ("document.preferences", json!({"horizontalUnits": "points"})),
                    ("app.deleteAllGuides", json!({})),
                    ("guide.add", json!({"orientation": "horizontal", "position": 100})),
                ] {
                    assert!(refused(app.run(id, params)), "{id}");
                }
                assert!(app.ui.rulers);
                assert!(Arc::ptr_eq(&app.session.active().unwrap().doc, &doc), "nothing changed");
            }
        }

        #[test]
        fn without_chrome_no_style_is_edited_not_even_as_a_preview() {
            let (mut app, ..) = bare_studio();
            let edit = json!({"name": "Body", "chars": {"size": 12}});
            assert!(refused(app.run("style.paragraph.edit", edit.clone())));
            assert!(refused(app.run("edit.preview", json!({"label": "x", "command": "style.paragraph.edit", "params": edit}))));
            let f = app.session.command_filter.unwrap();
            assert!(!f("style.paragraph.edit", &json!({"name": "Body", "chars": {"size": 12}})));
            assert!(f("font.list", &json!({})), "queries still run");
            assert!(!app.session.active().unwrap().is_dirty());
        }

        // ---- place: boxes (the book cover's back page) ----

        /// One page with the book cover's back-page boxes: a `place:text_0` text frame at
        /// [40, 40, 200, 100], a `place:barcode` group of two frames, an unlabelled frame and an
        /// `image:1` one. Not yet in embed mode. Returns (app, the text frame, the group, the
        /// group's first child, the unlabelled frame, the image frame).
        fn place_doc() -> (DesignApp, u64, u64, u64, u64, u64) {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({"pages": 1})).unwrap();
            let id = |v: serde_json::Value| v["id"].as_u64().unwrap();
            let text = id(app.run("frame.create", json!({"rect": [40, 40, 200, 100], "content": "text", "text": "뒤표지 글"})).unwrap());
            app.run("object.label", json!({"label": "place:text_0", "ids": [text]})).unwrap();
            let bar = id(app.run("frame.create", json!({"rect": [300, 500, 400, 560], "content": "graphic"})).unwrap());
            let digits = id(app.run("frame.create", json!({"rect": [300, 560, 400, 580], "content": "text", "text": "979-11"})).unwrap());
            let group = id(app.run("object.group", json!({"ids": [bar, digits]})).unwrap());
            app.run("object.label", json!({"label": "place:barcode", "ids": [group]})).unwrap();
            let other = id(app.run("frame.create", json!({"rect": [40, 300, 200, 400], "content": "text", "text": "가격"})).unwrap());
            let image = id(app.run("frame.create", json!({"rect": [300, 40, 500, 200], "content": "graphic"})).unwrap());
            app.run("object.label", json!({"label": "image:1", "ids": [image]})).unwrap();
            app.run("selection.set", json!({"ids": []})).unwrap();
            (app, text, group, bar, other, image)
        }

        /// [`place_doc`] as a studio's one document, 표지, not editable (as book_write's cover).
        fn place_studio(chrome: bool) -> (DesignApp, u64, u64, u64, u64, u64) {
            let (mut app, text, group, child, other, image) = place_doc();
            app.embed_begin(EmbedConfig {
                mode: EmbedMode::Studio,
                chrome,
                tools: false,
                documents: vec![DocConfig { name: "표지".into(), editable: false }],
                ..Default::default()
            });
            (app, text, group, child, other, image)
        }

        /// An item's bounds as a free move reports them: `[x, y, width, height]` (page 0 starts at 0).
        fn rect_of(app: &DesignApp, id: u64) -> [f64; 4] {
            let b = bounds(app, id);
            [b.x0, b.y0, b.width(), b.height()]
        }

        fn free_moved(label: &str, rect: [f64; 4]) -> EmbedEvent {
            EmbedEvent::FreeMoved { label: label.into(), page: 0, rect }
        }

        #[test]
        fn studio_leaves_only_place_items_unlocked() {
            for chrome in [true, false] {
                let (app, text, group, child, other, image) = place_studio(chrome);
                assert!(!locked(&app, text) && !locked(&app, group), "chrome: {chrome}");
                assert!(locked(&app, child), "a place: group's children stay locked: it moves as one");
                assert!(locked(&app, other) && locked(&app, image), "everything else, labelled or not");
                let st = app.session.active().unwrap();
                assert!(st.history.undo.is_empty() && !st.is_dirty());
            }
        }

        #[test]
        fn a_place_move_or_resize_passes_the_studio_backstop_and_reports_where() {
            for chrome in [true, false] {
                let (mut app, text, group, child, ..) = place_studio(chrome);
                assert_eq!(app.embed_poll(0.0), vec![]);
                // Through the command filter, as the selection tool's drag goes.
                app.session.execute("transform.move", &json!({"ids": [text], "dx": 30, "dy": 20})).unwrap();
                assert_eq!(app.embed_poll(0.1), vec![free_moved("place:text_0", [70.0, 60.0, 160.0, 60.0])], "chrome: {chrome}");
                assert_eq!(rect_of(&app, text), [70.0, 60.0, 160.0, 60.0], "not snapped");
                let child_was = app.session.active().unwrap().doc.item(designcraft_doc::ItemId(child)).unwrap().clone();
                app.session.execute("transform.resize", &json!({"ids": [group], "from": [300, 500, 400, 580], "to": [280, 480, 440, 600]})).unwrap();
                assert_eq!(app.embed_poll(0.2), vec![free_moved("place:barcode", [280.0, 480.0, 160.0, 120.0])]);
                let child_now = app.session.active().unwrap().doc.item(designcraft_doc::ItemId(child)).unwrap().clone();
                assert_eq!(child_now, child_was, "the group resizes by its transform; its children stay");
                assert_eq!(app.session.active().unwrap().history.undo.len(), 2);
                // Undo is a change like any other.
                app.run("edit.undo", json!({})).unwrap();
                assert_eq!(app.embed_poll(0.3), vec![free_moved("place:barcode", [300.0, 500.0, 100.0, 80.0])]);
                assert_eq!(app.embed_poll(0.4), vec![], "reported once");
            }
        }

        #[test]
        fn in_studio_nothing_but_a_place_item_moves() {
            let (mut app, text, _, child, other, image) = place_studio(false);
            let doc = app.session.active().unwrap().doc.clone();
            let _ = app.embed_poll(0.0);
            for id in [other, image, child] {
                let was = bounds(&app, id);
                app.session.execute_trusted("object.unlockAll", &json!({})).unwrap();
                app.session.execute("transform.move", &json!({"ids": [id], "dx": 30, "dy": 30})).unwrap();
                assert_eq!(app.embed_poll(0.1), vec![EmbedEvent::Rejected("change")], "{id}");
                assert_eq!(bounds(&app, id), was);
                assert!(locked(&app, id));
            }
            // A place: box may move and resize, nothing else.
            app.session.execute_trusted("transform.rotate", &json!({"ids": [text], "angle": 10})).unwrap();
            assert_eq!(app.embed_poll(0.2), vec![EmbedEvent::Rejected("change")]);
            assert_eq!(rect_of(&app, text), [40.0, 40.0, 160.0, 60.0]);
            assert_eq!(app.session.active().unwrap().doc.item(designcraft_doc::ItemId(text)), doc.item(designcraft_doc::ItemId(text)));
            // A copy or the content is refused before it runs.
            for p in [json!({"ids": [text], "dx": 5, "dy": 5, "copy": true}), json!({"ids": [text], "dx": 5, "dy": 5, "content": true})] {
                assert!(app.session.execute("transform.move", &p).is_err_and(|e| e.to_string().contains("not available here")), "{p}");
            }
        }

        #[test]
        fn a_move_of_locked_frames_in_studio_leaves_no_step() {
            let (mut app, _, _, _, other, _) = place_studio(true);
            let doc = app.session.active().unwrap().doc.clone();
            let _ = app.embed_poll(0.0);
            app.run("selection.set", json!({"ids": [other]})).unwrap();
            app.session.execute("transform.move", &json!({"dx": 30, "dy": 30})).unwrap();
            assert_eq!(app.embed_poll(0.1), vec![]);
            let st = app.session.active().unwrap();
            assert!(Arc::ptr_eq(&st.doc, &doc) && st.history.undo.is_empty() && !st.is_dirty());
        }

        #[test]
        fn in_proofread_a_place_box_moves_freely_as_a_bubble() {
            let (mut app, text, ..) = place_doc();
            let grid = grid_of(&app);
            app.embed_begin(EmbedConfig { grid: Some(grid), ..Default::default() });
            assert!(!locked(&app, text));
            app.session.execute("transform.move", &json!({"ids": [text], "dx": 7, "dy": 3})).unwrap();
            assert_eq!(app.embed_poll(0.0), vec![free_moved("place:text_0", [47.0, 43.0, 160.0, 60.0])]);
        }

        #[test]
        fn without_chrome_a_drag_moves_a_place_box_and_a_click_selects_it() {
            let (mut app, text, _, _, other, _) = place_studio(false);
            let mut canvas = Canvas::new(&mut app);
            let _ = app.embed_poll(0.0);
            canvas.drag(&mut app, (120.0, 70.0), (160.0, 100.0));
            let events = app.embed_poll(0.1);
            let [EmbedEvent::FreeMoved { label, page: 0, rect }] = events.as_slice() else { panic!("{events:?}") };
            assert_eq!(label, "place:text_0");
            // x moved by the drag; y may land a point or two off it (smart guides).
            assert!((rect[0] - 80.0).abs() < 0.5 && (rect[1] - 70.0).abs() < 3.0, "{rect:?}");
            assert_eq!(rect_of(&app, text), *rect);
            // A click (no drag) selects it, and names the paragraph under it as anywhere else.
            app.run("selection.set", json!({"ids": []})).unwrap();
            let c = bounds(&app, text).center();
            let at = Canvas::screen(&app, on_canvas(&app, c.x, c.y));
            canvas.tap(&mut app, at);
            let events = app.embed_poll(0.2);
            assert!(matches!(events.as_slice(), [EmbedEvent::ParagraphSelected { .. }]), "{events:?}");
            assert_eq!(app.session.active().unwrap().selection.items, [designcraft_doc::ItemId(text)]);
            // Selected, an arrow nudges it.
            let was = rect_of(&app, text);
            let key =
                egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
            canvas.frame(&mut app, vec![key]);
            assert_eq!(app.embed_poll(0.25), vec![free_moved("place:text_0", [was[0] + 1.0, was[1], was[2], was[3]])]);
            // A drag on a locked frame moves nothing and leaves no step.
            let doc = app.session.active().unwrap().doc.clone();
            let undo = app.session.active().unwrap().history.undo.len();
            let o = bounds(&app, other).center();
            canvas.drag(&mut app, (o.x, o.y), (o.x + 40.0, o.y + 30.0));
            assert_eq!(app.embed_poll(0.3), vec![]);
            let st = app.session.active().unwrap();
            assert!(st.doc == doc && st.history.undo.len() == undo);
        }

        /// The placed graphic's transform in its frame (graphic → frame space).
        fn graphic_in(app: &DesignApp, id: u64) -> [f64; 6] {
            let i = app.session.active().unwrap().doc.item(designcraft_doc::ItemId(id)).unwrap().clone();
            graphic_xf(&i).unwrap()
        }

        #[test]
        fn in_studio_a_press_anywhere_on_a_place_image_takes_the_frame_never_its_picture() {
            let (mut app, ..) = place_doc();
            let frame = app.run("frame.create", json!({"rect": [300, 250, 500, 430], "content": "graphic"})).unwrap()["id"].as_u64().unwrap();
            app.run("file.place", json!({"base64": png_base64(), "name": "a.png", "frame": frame})).unwrap();
            app.run("object.label", json!({"label": "place:image_1", "ids": [frame]})).unwrap();
            app.run("selection.set", json!({"ids": []})).unwrap();
            let docs = vec![DocConfig { name: "표지".into(), editable: false }];
            app.embed_begin(EmbedConfig { mode: EmbedMode::Studio, chrome: false, tools: true, documents: docs, ..Default::default() });
            let mut canvas = Canvas::new(&mut app);
            let _ = app.embed_poll(0.0);
            let inside = graphic_in(&app, frame);
            let centre = |app: &DesignApp| bounds(app, frame).center();
            // No content grabber, selected or hovered.
            let c = centre(&app);
            app.run("selection.set", json!({"ids": [frame]})).unwrap();
            assert!(app.session.content_grabbers(Some(on_canvas(&app, c.x, c.y)), app.view_info()).is_empty());
            app.run("selection.set", json!({"ids": []})).unwrap();
            // Off the centre, unselected; then at the centre, selected; then with its content
            // selected some other way: each drag moves the frame, the picture with it.
            let mut was = rect_of(&app, frame);
            for (k, content) in [(0, false), (1, false), (2, true)] {
                if content {
                    app.run("selection.set", json!({"ids": [frame], "content": true})).unwrap();
                }
                let c = centre(&app);
                let from = if k == 0 { (c.x - 60.0, c.y - 50.0) } else { (c.x, c.y) };
                canvas.drag(&mut app, from, (from.0 + 40.0, from.1 + 20.0));
                let events = app.embed_poll(0.1 + k as f64);
                let [EmbedEvent::FreeMoved { label, page: 0, rect }] = events.as_slice() else { panic!("press {k}: {events:?}") };
                assert_eq!(label, "place:image_1");
                assert!((rect[0] - (was[0] + 40.0)).abs() < 0.5 && (rect[2] - was[2]).abs() < 1e-6, "press {k}: {rect:?} vs {was:?}");
                assert_eq!(graphic_in(&app, frame), inside, "press {k}: the picture stays put in its frame");
                let sel = &app.session.active().unwrap().selection;
                assert!(sel.items == [designcraft_doc::ItemId(frame)] && !sel.content, "press {k}: the frame is selected, not its picture");
                was = *rect;
            }
        }

        // ---- formulaSelected: a click on a typeset formula in 교정/교열 ----

        /// A text frame holding three inline 24×40 pt objects, each taller than its line as a
        /// display formula is: `math:0:0:0` after "Before ", `image:2` after "after ", and an
        /// unlabelled one after "and ". Returns (app, the story). Not yet in embed mode.
        fn formula_doc() -> (DesignApp, u64) {
            let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
            app.run("file.new", json!({})).unwrap();
            let r = app.run("frame.create", json!({"rect": [72, 72, 400, 400], "content": "text", "text": "Before after and more words."})).unwrap();
            let sid = r["story"].as_u64().unwrap();
            app.run("object.label", json!({"label": "story:main", "ids": [r["id"]]})).unwrap();
            // From the end, so each position is still the one in the text above.
            for (pos, label) in [(17, ""), (13, "image:2"), (7, "math:0:0:0")] {
                let b = app.run("frame.create", json!({"rect": [450, 450, 474, 490]})).unwrap()["id"].as_u64().unwrap();
                if !label.is_empty() {
                    app.run("object.label", json!({"label": label, "ids": [b]})).unwrap();
                }
                app.run("anchored.insert", json!({"ids": [b], "story": sid, "pos": pos})).unwrap();
            }
            app.run("selection.set", json!({"ids": []})).unwrap();
            (app, sid)
        }

        /// The canvas boxes of the story's placed objects, in the story's order (the frame's
        /// inner space is spread space here).
        pub(crate) fn object_boxes(app: &DesignApp, story: u64) -> Vec<designcraft_geom::Rect> {
            let d = app.session.active().unwrap().doc.clone();
            let cs = app.session.cache.get(&d, designcraft_doc::StoryId(story), None);
            let xf = CanvasLayout::new(&d, false).xf(SpreadRef::Doc(0));
            let mut objects = cs.frames[0].objects.clone();
            objects.sort_by_key(|o| o.index);
            objects
                .iter()
                .map(|o| xf.transform_rect_bbox(designcraft_geom::Rect::new(o.origin.x, o.origin.y, o.origin.x + o.size.0, o.origin.y + o.size.1)))
                .collect()
        }

        fn twice(r: designcraft_geom::Rect) -> designcraft_geom::Rect {
            designcraft_geom::Rect::new(r.x0 * 2.0, r.y0 * 2.0, r.x1 * 2.0, r.y1 * 2.0)
        }

        fn formula(rect: designcraft_geom::Rect) -> EmbedEvent {
            EmbedEvent::FormulaSelected { label: "math:0:0:0".into(), rect: [rect.x0, rect.y0, rect.width(), rect.height()] }
        }

        #[test]
        fn a_pick_on_a_formula_reports_formula_selected_with_its_box_and_changes_nothing() {
            let (mut app, sid) = formula_doc();
            app.embed_begin(EmbedConfig::default());
            let _ = app.embed_poll(0.0);
            let (doc, sel) = {
                let st = app.session.active().unwrap();
                (st.doc.clone(), st.selection.clone())
            };
            let m = object_boxes(&app, sid)[0];
            // Its centre, its right half (where a glyph hit gives the next character), its top
            // (above the line's glyphs).
            for p in [m.center(), designcraft_geom::Point::new(m.x1 - 2.0, m.center().y), designcraft_geom::Point::new(m.center().x, m.y0 + 2.0)] {
                assert!(app.embed_pick_formula(p, twice), "{p:?}");
            }
            let want = formula(twice(m));
            assert_eq!(app.embed_poll(0.0), vec![want.clone(), want.clone(), want]);
            let st = app.session.active().unwrap();
            assert!(Arc::ptr_eq(&st.doc, &doc) && st.selection == sel, "no caret, no change");
            assert_eq!(app.embed_poll(0.0), vec![], "sent once");
        }

        #[test]
        fn a_pending_text_edit_goes_before_the_formula_and_only_once() {
            let (mut app, sid) = formula_doc();
            app.embed_begin(EmbedConfig::default());
            let _ = app.embed_poll(0.0);
            // Typed at the end of the paragraph: held back while the caret stays in it.
            let end = app.session.active().unwrap().doc.story(designcraft_doc::StoryId(sid)).unwrap().text.len() - 1;
            app.run("text.select", json!({"story": sid, "anchor": end, "focus": end})).unwrap();
            app.run("text.insert", json!({"text": "!"})).unwrap();
            assert_eq!(app.embed_poll(0.1), vec![], "pending");
            let m = object_boxes(&app, sid)[0];
            assert!(app.embed_pick_formula(m.center(), twice));
            let text = paragraphs(&app, sid)[0].clone();
            assert!(text.ends_with("words!."), "{text}");
            let edited = EmbedEvent::TextEdited { story: "main".into(), paragraph: 0, text, cell: None };
            assert_eq!(app.embed_poll(0.2), vec![edited, formula(twice(m))], "the host sees the edit first");
            assert_eq!(app.embed_poll(5.0), vec![], "and not again");
        }

        #[test]
        fn a_pick_on_text_an_image_or_an_unlabelled_object_reports_nothing() {
            let (mut app, sid) = formula_doc();
            app.embed_begin(EmbedConfig::default());
            let _ = app.embed_poll(0.0);
            let b = object_boxes(&app, sid);
            let beside = designcraft_geom::Point::new(b[0].x1 + 4.0, b[0].y1 - 3.0);
            for p in [beside, b[1].center(), b[2].center()] {
                assert!(!app.embed_pick_formula(p, twice), "{p:?}");
            }
            assert_eq!(app.embed_poll(0.0), vec![]);
        }

        /// Drives the canvas as the browser would: frames of input at an egui zoom factor of 2
        /// (each egui point two CSS pixels), with the time going on so clicks don't pair up.
        struct Canvas {
            ctx: egui::Context,
            time: f64,
        }

        impl Canvas {
            fn new(app: &mut DesignApp) -> Self {
                let ctx = egui::Context::default();
                ctx.set_zoom_factor(2.0);
                let mut c = Canvas { ctx, time: 0.0 };
                c.frame(app, vec![]);
                c.frame(app, vec![]);
                app.run("view.fitSpread", json!({})).unwrap();
                c.frame(app, vec![]);
                c
            }

            fn frame(&mut self, app: &mut DesignApp, events: Vec<egui::Event>) {
                self.time += 1.0;
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0))),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                };
                let mut out = self.ctx.run_ui(raw, |ui| crate::canvas::show(app, ui));
                out.textures_delta.clear();
            }

            /// The screen position (egui points) of canvas point `p`.
            fn screen(app: &DesignApp, p: designcraft_geom::Point) -> egui::Pos2 {
                crate::canvas::Xf::new(app.canvas_rect.unwrap(), app.view().unwrap()).to_screen(p)
            }

            /// A primary press at `p`, a drag of 30 points right, the release.
            fn click(&mut self, app: &mut DesignApp, p: egui::Pos2) {
                let button =
                    |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                let to = p + egui::vec2(30.0, 0.0);
                self.frame(app, vec![egui::Event::PointerMoved(p), button(p, true)]);
                self.frame(app, vec![egui::Event::PointerMoved(to)]);
                self.frame(app, vec![button(to, false)]);
                self.frame(app, vec![]);
            }

            /// A primary press at `p` and its release, without moving: a click (in one frame, as
            /// each frame here is a second later than the last, past egui's click duration).
            fn tap(&mut self, app: &mut DesignApp, p: egui::Pos2) {
                let button =
                    |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                self.frame(app, vec![egui::Event::PointerMoved(p), button(p, true), button(p, false)]);
                self.frame(app, vec![]);
            }

            /// A primary press at spread 0's point `from`, a drag in steps to `to`, the release.
            fn drag(&mut self, app: &mut DesignApp, from: (f64, f64), to: (f64, f64)) {
                let (a, b) = (Self::screen(app, on_canvas(app, from.0, from.1)), Self::screen(app, on_canvas(app, to.0, to.1)));
                let button =
                    |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                self.frame(app, vec![egui::Event::PointerMoved(a), button(a, true)]);
                for k in 1..=4 {
                    self.frame(app, vec![egui::Event::PointerMoved(a + (b - a) * (k as f32 / 4.0))]);
                }
                self.frame(app, vec![button(b, false)]);
                self.frame(app, vec![]);
            }
        }

        #[test]
        fn a_click_on_a_formula_with_either_tool_reports_it_in_css_pixels_and_places_no_caret() {
            for tool in TOOLS {
                let (mut app, sid) = formula_doc();
                app.embed_begin(EmbedConfig::default());
                app.run("tool.select", json!({"tool": tool})).unwrap();
                let mut canvas = Canvas::new(&mut app);
                let _ = app.embed_poll(0.0);
                let (doc, sel) = {
                    let st = app.session.active().unwrap();
                    (st.doc.clone(), st.selection.clone())
                };
                let m = object_boxes(&app, sid)[0];
                let on_screen = egui::Rect::from_two_pos(
                    Canvas::screen(&app, designcraft_geom::Point::new(m.x0, m.y0)),
                    Canvas::screen(&app, designcraft_geom::Point::new(m.x1, m.y1)),
                );
                // Its right half: there a glyph hit gives the character after it.
                let at = Canvas::screen(&app, designcraft_geom::Point::new(m.x1 - 2.0, m.center().y));
                canvas.click(&mut app, at);
                let events = app.embed_poll(5.0);
                let Some(EmbedEvent::FormulaSelected { label, rect }) = events.first() else { panic!("{tool}: {events:?}") };
                assert_eq!(label, "math:0:0:0");
                // CSS px: the box on screen (the canvas rect's offset in it) at zoom factor 2.
                let want = [on_screen.min.x * 2.0, on_screen.min.y * 2.0, on_screen.width() * 2.0, on_screen.height() * 2.0];
                assert!(rect.iter().zip(want).all(|(a, b)| (*a as f32 - b).abs() < 0.01), "{tool}: {rect:?} {want:?}");
                assert!(rect[0] > 0.0 && rect[1] > 0.0, "inside the viewport");
                assert_eq!(events.len(), 1, "{tool}: {events:?}");
                let st = app.session.active().unwrap();
                assert!(Arc::ptr_eq(&st.doc, &doc), "{tool}: nothing changed");
                assert_eq!(st.selection, sel, "{tool}: no caret, no selection, not even from the drag or the release");
                assert!(st.interaction.is_none());
            }
        }

        #[test]
        fn a_click_on_text_beside_a_formula_still_places_the_caret() {
            let (mut app, sid) = formula_doc();
            app.embed_begin(EmbedConfig::default());
            app.run("tool.select", json!({"tool": "type"})).unwrap();
            let mut canvas = Canvas::new(&mut app);
            let _ = app.embed_poll(0.0);
            let b = object_boxes(&app, sid);
            let p = Canvas::screen(&app, designcraft_geom::Point::new(b[0].x1 + 4.0, b[0].y1 - 3.0));
            canvas.frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(p),
                    egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() },
                ],
            );
            canvas.frame(
                &mut app,
                vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }],
            );
            canvas.frame(&mut app, vec![]);
            let t = app.session.active().unwrap().selection.text.expect("a caret");
            assert_eq!(t.story.0, sid);
            assert!(!app.embed_poll(5.0).iter().any(|e| matches!(e, EmbedEvent::FormulaSelected { .. })));
        }

        #[test]
        fn studio_and_the_full_editor_report_no_formula() {
            let (mut app, sid) = formula_doc();
            let m = object_boxes(&app, sid)[0];
            assert!(!app.embed_pick_formula(m.center(), twice), "the full editor");
            for config in [studio_config(), bare_config()] {
                let (mut app, _) = formula_doc();
                app.embed_begin(config);
                let _ = app.embed_poll(0.0);
                assert!(!app.embed_pick_formula(m.center(), twice));
                assert_eq!(app.embed_poll(0.0), vec![]);
            }
        }

        mod unused_keys {
            use super::*;
            use egui::{Key, Modifiers};

            fn press(key: Key, modifiers: Modifiers) -> egui::Event {
                egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
            }

            fn bare(key: Key) -> Vec<egui::Event> {
                vec![press(key, Modifiers::NONE)]
            }

            fn unused(events: &[EmbedEvent]) -> Vec<&'static str> {
                events.iter().filter_map(|e| if let EmbedEvent::UnusedKey(k) = e { Some(*k) } else { None }).collect()
            }

            /// A press and release at item `id`'s centre, on the first spread (no drag).
            fn click_on(app: &mut DesignApp, canvas: &mut Canvas, id: u64) {
                let c = app.session.active().unwrap().doc.item(ItemId(id)).unwrap().bounds().center();
                let p = Canvas::screen(app, on_canvas(app, c.x, c.y));
                let button =
                    |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                canvas.frame(app, vec![egui::Event::PointerMoved(p), button(true)]);
                canvas.frame(app, vec![button(false)]);
                canvas.frame(app, vec![]);
            }

            /// `text_doc`, its main frame, and the canvas, with the load's first events gone.
            fn body_text() -> (DesignApp, Canvas, u64, u64) {
                let (mut app, sid) = text_doc();
                let frame = app.session.active().unwrap().doc.story(designcraft_doc::StoryId(sid)).unwrap().frames[0].0;
                let canvas = Canvas::new(&mut app);
                let _ = app.embed_poll(0.0);
                (app, canvas, sid, frame)
            }

            #[test]
            fn an_arrow_with_nothing_selected_is_the_hosts_held_down_too() {
                let (mut app, mut canvas, _, _) = body_text();
                app.run("selection.set", json!({"ids": []})).unwrap();
                let keys = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown];
                canvas.frame(&mut app, keys.iter().map(|k| press(*k, Modifiers::NONE)).collect());
                assert_eq!(unused(&app.embed_poll(0.1)), ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]);
                let held = egui::Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: true, modifiers: Modifiers::NONE };
                canvas.frame(&mut app, vec![held]);
                assert_eq!(app.embed_poll(0.2), [EmbedEvent::UnusedKey("ArrowRight")]);
                assert_eq!(app.embed_poll(0.3), [], "each press once");
            }

            #[test]
            fn an_arrow_on_clicked_body_text_is_the_hosts_and_touches_nothing() {
                let (mut app, mut canvas, _, frame) = body_text();
                app.run("selection.set", json!({"ids": []})).unwrap();
                click_on(&mut app, &mut canvas, frame);
                let _ = app.embed_poll(0.1);
                let (doc, undo) = {
                    let st = app.session.active().unwrap();
                    assert_eq!(st.selection.items, [ItemId(frame)], "the click selects the locked frame");
                    assert!(locked(&app, frame));
                    (st.doc.clone(), st.history.undo.len())
                };
                canvas.frame(&mut app, bare(Key::ArrowRight));
                assert_eq!(app.embed_poll(0.2), [EmbedEvent::UnusedKey("ArrowRight")], "and no rejected");
                let st = app.session.active().unwrap();
                assert!(Arc::ptr_eq(&st.doc, &doc), "no empty edit");
                assert_eq!(st.history.undo.len(), undo, "no empty undo step");
            }

            #[test]
            fn an_arrow_moves_a_labelled_frame_and_stays_in_the_embed() {
                let (mut app, id) = frame_doc();
                let mut canvas = Canvas::new(&mut app);
                let _ = app.embed_poll(0.0);
                app.run("selection.set", json!({"ids": [id]})).unwrap();
                let was = bounds(&app, id);
                canvas.frame(&mut app, bare(Key::ArrowRight));
                assert_eq!(bounds(&app, id).x0, was.x0 + 1.0);
                let events = app.embed_poll(0.1);
                assert!(matches!(events.as_slice(), [EmbedEvent::FrameMoved { .. }]), "{events:?}");
            }

            #[test]
            fn a_labelled_frame_selected_with_a_locked_one_keeps_the_arrow() {
                let (mut app, body, _, image) = embedded();
                let mut canvas = Canvas::new(&mut app);
                let _ = app.embed_poll(0.0);
                app.run("selection.set", json!({"ids": [body, image]})).unwrap();
                let was = bounds(&app, image);
                canvas.frame(&mut app, bare(Key::ArrowDown));
                assert!(unused(&app.embed_poll(0.1)).is_empty());
                assert_eq!(bounds(&app, image).y0, was.y0 + 1.0);
            }

            #[test]
            fn a_caret_keeps_the_arrow_though_it_cant_go_further() {
                let (mut app, mut canvas, sid, _) = body_text();
                app.run("tool.select", json!({"tool": "type"})).unwrap();
                app.run("text.select", json!({"story": sid, "anchor": 0, "focus": 0})).unwrap();
                canvas.frame(&mut app, bare(Key::ArrowRight));
                assert_eq!(app.session.active().unwrap().selection.text.unwrap().focus, "첫".len(), "the arrow moved the caret");
                app.run("text.select", json!({"story": sid, "anchor": 0, "focus": 0})).unwrap();
                canvas.frame(&mut app, bare(Key::ArrowLeft));
                assert!(unused(&app.embed_poll(0.1)).is_empty());
            }

            #[test]
            fn the_type_tool_without_a_caret_has_nothing_to_move() {
                let (mut app, mut canvas, _, _) = body_text();
                app.run("tool.select", json!({"tool": "type"})).unwrap();
                app.run("selection.set", json!({"ids": []})).unwrap();
                canvas.frame(&mut app, bare(Key::ArrowUp));
                assert_eq!(unused(&app.embed_poll(0.1)), ["ArrowUp"]);
            }

            #[test]
            fn an_arrow_moves_an_images_content_and_comes_back_as_content_moved() {
                let (mut app, id) = placed_doc(Some("image:1"));
                let mut canvas = Canvas::new(&mut app);
                let _ = app.embed_poll(0.0);
                app.run("selection.set", json!({"ids": [id], "content": true})).unwrap();
                let (frame, was) = on_page(&app, id);
                canvas.frame(&mut app, bare(Key::ArrowRight));
                let events = app.embed_poll(0.1);
                assert!(unused(&events).is_empty(), "{events:?}");
                let (label, page, f, content) = the_content_move(&events);
                assert_eq!((label, page), ("image:1", 1));
                assert!(near(f, frame), "the frame stays");
                assert!(near(content, [was[0] + 1.0, was[1], was[2], was[3]]), "{content:?} vs {was:?}");
            }

            #[test]
            fn content_selected_in_another_labelled_frame_is_the_hosts_rather_than_rejected() {
                let (mut app, id) = placed_doc(Some("table:7"));
                let mut canvas = Canvas::new(&mut app);
                let _ = app.embed_poll(0.0);
                app.run("selection.set", json!({"ids": [id], "content": true})).unwrap();
                let doc = app.session.active().unwrap().doc.clone();
                canvas.frame(&mut app, bare(Key::ArrowRight));
                assert_eq!(app.embed_poll(0.1), [EmbedEvent::UnusedKey("ArrowRight")]);
                assert!(Arc::ptr_eq(&app.session.active().unwrap().doc, &doc));
            }

            #[test]
            fn a_modifier_or_another_key_is_never_the_hosts() {
                let (mut app, mut canvas, _, _) = body_text();
                app.run("selection.set", json!({"ids": []})).unwrap();
                for modifiers in [Modifiers::SHIFT, Modifiers::ALT, Modifiers::CTRL, Modifiers::COMMAND, Modifiers::MAC_CMD] {
                    canvas.frame(&mut app, vec![press(Key::ArrowRight, modifiers)]);
                }
                for key in [Key::Home, Key::End, Key::Enter, Key::Tab, Key::Backspace] {
                    canvas.frame(&mut app, bare(key));
                }
                assert_eq!(app.embed_poll(0.1), []);
            }

            #[test]
            fn studio_never_sends_it() {
                for mut app in [studio().app, bare_studio().0] {
                    let mut canvas = Canvas::new(&mut app);
                    let _ = app.embed_poll(0.0);
                    app.run("selection.set", json!({"ids": []})).unwrap();
                    canvas.frame(&mut app, bare(Key::ArrowRight));
                    assert!(!app.embed_unused_key(Key::ArrowRight, Modifiers::NONE));
                    assert!(unused(&app.embed_poll(0.1)).is_empty());
                }
            }

            #[test]
            fn not_before_a_document_is_loaded_nor_in_the_full_editor() {
                let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
                app.embed_begin(EmbedConfig::default());
                assert!(app.embed.as_ref().unwrap().proofread(), "the state before the first load");
                let mut canvas = Canvas { ctx: egui::Context::default(), time: 0.0 };
                canvas.frame(&mut app, bare(Key::ArrowRight));
                assert!(!app.embed_unused_key(Key::ArrowRight, Modifiers::NONE));
                assert_eq!(app.embed_poll(0.1), []);

                let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
                app.run("file.new", json!({})).unwrap();
                assert!(!app.embed_unused_key(Key::ArrowRight, Modifiers::NONE));
            }
        }

        /// A picture book page (`picture:`): the frame stays, its picture moves.
        mod pictures {
            use super::*;
            use egui::{Key, Modifiers};

            struct Page {
                app: DesignApp,
                canvas: Canvas,
                picture: u64,
                bubble: u64,
                /// The page's width and height.
                size: (f64, f64),
            }

            /// One page filled by a `picture:0` frame holding a placed 200 × 100 px graphic, and a
            /// `bubble:1` group over the page's middle (where the picture's content grabber is), in
            /// embed mode without a grid, its load's first events gone.
            fn picture_page() -> Page {
                let mut app = DesignApp::new(Session::new(), Services { inbox: Some(Inbox::default()), ..Default::default() });
                app.run("file.new", json!({"pages": 1})).unwrap();
                let (w, h) = {
                    let p = &app.session.active().unwrap().doc.spreads[0].pages[0];
                    (p.width, p.height)
                };
                let picture = app.run("frame.create", json!({"rect": [0, 0, w, h], "content": "graphic"})).unwrap()["id"].as_u64().unwrap();
                app.run("file.place", json!({"base64": png_base64(), "name": "a.png", "frame": picture})).unwrap();
                app.run("object.label", json!({"label": "picture:0", "ids": [picture]})).unwrap();
                let (cx, cy) = (w / 2.0, h / 2.0);
                let a = app.run("frame.create", json!({"rect": [cx - 60.0, cy - 40.0, cx + 60.0, cy + 40.0], "content": "graphic"})).unwrap();
                let b = app.run("frame.create", json!({"rect": [cx - 40.0, cy - 20.0, cx + 40.0, cy + 20.0], "content": "text"})).unwrap();
                let ids = json!([a["id"].as_u64().unwrap(), b["id"].as_u64().unwrap()]);
                let bubble = app.run("object.group", json!({"ids": ids})).unwrap()["id"].as_u64().unwrap();
                app.run("object.label", json!({"label": "bubble:1", "ids": [bubble]})).unwrap();
                app.embed_begin(EmbedConfig::default());
                let canvas = Canvas::new(&mut app);
                let _ = app.embed_poll(0.0);
                Page { app, canvas, picture, bubble, size: (w, h) }
            }

            /// The item's bounds and its graphic's (if any), as `[x, y, width, height]` on page 1.
            fn rects(app: &DesignApp, id: u64) -> ([f64; 4], Option<[f64; 4]>) {
                let i = app.session.active().unwrap().doc.item(ItemId(id)).unwrap().clone();
                let r = |r: Rect| [r.x0, r.y0, r.width(), r.height()];
                (r(i.bounds()), graphic_bounds(&i).map(r))
            }

            #[test]
            fn a_drag_on_the_picture_moves_its_content_not_the_frame() {
                let Page { mut app, mut canvas, picture, size: (w, h), .. } = picture_page();
                app.run("selection.set", json!({"ids": []})).unwrap();
                let (frame, Some(was)) = rects(&app, picture) else { panic!() };
                assert!(near(frame, [0.0, 0.0, w, h]));
                // Beside the bubble, nothing selected: a plain press on the picture.
                canvas.drag(&mut app, (w * 0.2, h * 0.5), (w * 0.2 + 40.0, h * 0.5));
                let st = app.session.active().unwrap();
                assert!(st.selection.content && st.selection.items == [ItemId(picture)], "the press took the picture's content");
                let events = app.embed_poll(0.1);
                let (label, page, f, content) = the_content_move(&events);
                assert_eq!((label, page), ("picture:0", 0));
                assert!(near(f, frame), "the frame stays: {f:?}");
                assert!((content[0] - (was[0] + 40.0)).abs() < 0.5, "{content:?} vs {was:?}");
                assert!((content[2] - was[2]).abs() < 0.01 && (content[3] - was[3]).abs() < 0.01, "same size");
                assert!(near(rects(&app, picture).0, frame));
            }

            #[test]
            fn the_picture_frame_never_moves_and_never_reports_frame_moved() {
                let Page { mut app, mut canvas, picture, .. } = picture_page();
                let before = rects(&app, picture);
                // Moved as a frame anyway (it's selected as one): taken back.
                app.session.execute("transform.move", &json!({"ids": [picture], "dx": 30, "dy": 20})).unwrap();
                assert_ne!(rects(&app, picture), before);
                assert_eq!(app.embed_poll(0.1), [EmbedEvent::Rejected("change")]);
                assert_eq!(rects(&app, picture), before);
                // Resized: the same.
                let b = bounds(&app, picture);
                let (from, to) = ([b.x0, b.y0, b.x1, b.y1], [b.x0, b.y0, b.x1 - 50.0, b.y1 - 50.0]);
                app.session.execute("transform.resize", &json!({"from": from, "to": to, "ids": [picture]})).unwrap();
                assert_eq!(app.embed_poll(0.2), [EmbedEvent::Rejected("change")]);
                assert_eq!(rects(&app, picture), before);
                // The frame selected, an arrow has nothing to move: the host's, and nothing changes.
                app.run("selection.set", json!({"ids": [picture]})).unwrap();
                let doc = app.session.active().unwrap().doc.clone();
                canvas.frame(
                    &mut app,
                    vec![egui::Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
                );
                assert_eq!(app.embed_poll(0.3), [EmbedEvent::UnusedKey("ArrowRight")]);
                assert!(Arc::ptr_eq(&app.session.active().unwrap().doc, &doc));
            }

            #[test]
            fn an_arrow_moves_the_selected_picture_content() {
                let Page { mut app, mut canvas, picture, .. } = picture_page();
                app.run("selection.set", json!({"ids": [picture], "content": true})).unwrap();
                let (frame, Some(was)) = rects(&app, picture) else { panic!() };
                canvas.frame(
                    &mut app,
                    vec![egui::Event::Key { key: Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }],
                );
                let events = app.embed_poll(0.1);
                let (label, page, f, content) = the_content_move(&events);
                assert_eq!((label, page), ("picture:0", 0));
                assert!(near(f, frame));
                assert!(near(content, [was[0], was[1] + 1.0, was[2], was[3]]), "{content:?} vs {was:?}");
            }

            #[test]
            fn fitting_reaches_the_picture_content() {
                let Page { mut app, picture, .. } = picture_page();
                app.run("selection.set", json!({"ids": [picture]})).unwrap();
                app.run("object.fit", json!({"mode": "fitProportionally"})).unwrap();
                let events = app.embed_poll(0.1);
                assert_eq!(the_content_move(&events).0, "picture:0");
            }

            #[test]
            fn a_bubble_over_the_picture_still_moves_as_a_bubble() {
                let Page { mut app, mut canvas, picture, bubble, size: (w, h) } = picture_page();
                // The picture's content selected: its grabber sits in the page's middle, under the bubble.
                app.run("selection.set", json!({"ids": [picture], "content": true})).unwrap();
                let pic = rects(&app, picture);
                let (was, _) = rects(&app, bubble);
                canvas.drag(&mut app, (w / 2.0, h / 2.0), (w / 2.0 + 40.0, h / 2.0 + 30.0));
                let events = app.embed_poll(0.1);
                let [EmbedEvent::FreeMoved { label, page: 0, rect }] = events.as_slice() else { panic!("{events:?}") };
                assert_eq!(label, "bubble:1");
                assert!((rect[0] - (was[0] + 40.0)).abs() < 0.5, "{rect:?} vs {was:?}");
                assert_eq!(rects(&app, picture), pic, "the picture stays as it was");
                assert_eq!(app.session.active().unwrap().selection.items, [ItemId(bubble)]);
                // And with nothing selected first, the same.
                app.run("selection.set", json!({"ids": []})).unwrap();
                let (was, _) = rects(&app, bubble);
                let c = (was[0] + was[2] / 2.0, was[1] + was[3] / 2.0);
                canvas.drag(&mut app, c, (c.0 - 20.0, c.1));
                let events = app.embed_poll(0.2);
                assert!(matches!(events.as_slice(), [EmbedEvent::FreeMoved { .. }]), "{events:?}");
                assert_eq!(rects(&app, picture), pic);
            }
        }

        mod tools_panel {
            use super::*;
            use egui_kittest::kittest::Queryable;

            fn window(app: DesignApp) -> egui_kittest::Harness<'static, crate::test_window::Window> {
                crate::test_window::open(app, egui::vec2(1200.0, 800.0))
            }

            fn shown(h: &egui_kittest::Harness<'static, crate::test_window::Window>, label: &str) -> bool {
                h.query_by_label(label).is_some()
            }

            #[test]
            fn a_proofread_embed_draws_only_the_selection_and_type_tools() {
                let (app, ..) = embedded();
                let h = window(app);
                assert!(shown(&h, "Selection Tool (V)") && shown(&h, "Type Tool (T)"));
                for label in ["Direct Selection Tool (A)", "Hand Tool (H)", "Fill (X)", "Toggle double column"] {
                    assert!(!shown(&h, label), "{label}");
                }
                assert_eq!(crate::test_window::panel_rect(&h, "tools").width(), 8.0 + crate::toolbar::BTN + 8.0);
            }

            #[test]
            fn tools_false_draws_no_tools_panel() {
                let (mut app, ..) = embedded();
                app.embed_begin(EmbedConfig { tools: false, ..Default::default() });
                let h = window(app);
                assert!(!shown(&h, "Selection Tool (V)") && !shown(&h, "Type Tool (T)"));
            }

            #[test]
            fn a_click_on_a_tool_reports_it() {
                let (app, ..) = embedded();
                let mut h = window(app);
                let _ = h.state_mut().app.embed_poll(0.0);
                h.get_by_label("Type Tool (T)").click();
                h.run_steps(3);
                assert_eq!(h.state().app.session.tool_id(), "type");
                assert!(h.state_mut().app.embed_poll(0.0).contains(&EmbedEvent::Tool("type")));
                h.get_by_label("Selection Tool (V)").click();
                h.run_steps(3);
                assert!(h.state_mut().app.embed_poll(0.0).contains(&EmbedEvent::Tool("selection")));
            }

            #[test]
            fn studio_shows_only_its_working_tools() {
                let Studio { app, .. } = studio();
                let h = window(app);
                for label in ["Selection Tool (V)", "Hand Tool (H)", "Zoom Tool (Z)"] {
                    assert!(shown(&h, label), "{label}");
                }
                for label in ["Type Tool (T)", "Pen Tool (P)", "Rectangle Frame Tool (F)"] {
                    assert!(!shown(&h, label), "{label}");
                }
            }

            #[test]
            fn a_studio_without_chrome_draws_its_three_tools_when_the_host_asks() {
                let (app, ..) = place_studio(false);
                assert!(!shown(&window(app), "Selection Tool (V)"), "none by default (tools: false)");
                let (mut app, ..) = place_studio(false);
                let docs = vec![DocConfig { name: "표지".into(), editable: false }];
                app.embed_begin(EmbedConfig { mode: EmbedMode::Studio, chrome: false, tools: true, documents: docs, ..Default::default() });
                let h = window(app);
                for label in ["Selection Tool (V)", "Hand Tool (H)", "Zoom Tool (Z)"] {
                    assert!(shown(&h, label), "{label}");
                }
                for label in ["Type Tool (T)", "Fill (X)", "Toggle double column"] {
                    assert!(!shown(&h, label), "{label}");
                }
                assert_eq!(crate::test_window::panel_rect(&h, "tools").width(), 8.0 + crate::toolbar::BTN + 8.0);
            }

            #[test]
            fn the_hosts_tooltips_replace_the_editors_own() {
                let tips = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                let (mut app, ..) = embedded();
                app.embed_begin(EmbedConfig { tool_tips: tips(&[("type", "글자 고치기"), ("pen", "없는 도구")]), ..Default::default() });
                let h = window(app);
                assert!(shown(&h, "글자 고치기") && !shown(&h, "Type Tool (T)"));
                assert!(shown(&h, "Selection Tool (V)"), "a tool the host didn't name keeps its own");
                let (mut app, ..) = place_studio(false);
                let docs = vec![DocConfig { name: "표지".into(), editable: false }];
                let t = tips(&[("selection", "선택 (V)"), ("hand", "손"), ("zoom", "확대")]);
                app.embed_begin(EmbedConfig {
                    mode: EmbedMode::Studio,
                    chrome: false,
                    tools: true,
                    documents: docs,
                    tool_tips: t,
                    ..Default::default()
                });
                let h = window(app);
                for label in ["선택 (V)", "손", "확대"] {
                    assert!(shown(&h, label), "{label}");
                }
                assert!(!shown(&h, "Hand Tool (H)"));
            }

            #[test]
            fn the_full_app_keeps_every_tool() {
                let h = window(DesignApp::new(Session::new(), Services::default()));
                for label in ["Selection Tool (V)", "Direct Selection Tool (A)", "Type Tool (T)", "Zoom Tool (Z)", "Fill (X)", "Toggle double column"]
                {
                    assert!(shown(&h, label), "{label}");
                }
            }
        }
    }
}
