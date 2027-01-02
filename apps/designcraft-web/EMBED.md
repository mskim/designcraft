# Embedding DesignCraft as a spread editor (`?embed`)

With `?embed` on its URL, the web app runs as an embedded spread editor: book_write's 지면. A
host page loads one document into it, with the book's fonts. (Studio mode, book_write's
디자인수정, opens several documents as tabs and changes styles only: see below.) The person reading it can correct
text, move or resize labelled frames, which snap to the grid, and move or scale the picture inside
an image frame or a picture book page's picture frame. The editor reports each edit to the host, and the host saves it.

The editor reports what changed. It never interprets an edit; that is the host's job.

Code: `crates/ui-egui/src/embed.rs` (limits, snapping, change tracking),
`DesignApp::embed_begin` / `embed_poll` in `crates/ui-egui/src/lib.rs`,
`apps/designcraft-web/src/embed_protocol.rs` (the messages) and `embed_bridge.rs` (postMessage,
fetching). To try it by hand: `packaging/web/embed-harness.html`.

## Building and serving

- Build the bundle as usual: `trunk build --release` in `apps/designcraft-web` (or
  `packaging/web/package.sh`). It lands in `dist/web/`.
- Serve it from **the host's own origin**, e.g. `/designcraft-web/index.html?embed`. The editor
  accepts messages only from its own origin and posts only to it, so a cross-origin host gets
  nothing.
- Build it at the same revision as the `designcraft-cli` that lays the pages out
  (`DESIGNCRAFT_REV`), so the browser and the server engines are the same build.
- The `.wasm` is about 49 MB raw. Precompress it (`brotli -k *.wasm *.js`) and serve
  `Content-Encoding: br`, with `Content-Type: application/wasm`.
- Cache the hashed `.wasm` and `.js` forever (`Cache-Control: public, max-age=31536000,
  immutable`) under a path keyed by the revision, and send `index.html` with `no-cache`.
- The rest of `packaging/web/README.md` (HOSTING.md) applies: MIME types, HTTPS for WebGPU,
  `?webgl` and `?cpu`.

## Messages

Both directions use `postMessage` with a **JSON string** (`JSON.stringify` the object before
sending, `JSON.parse` what arrives), not a structured object. A message the editor can't read
(not a string, not JSON, an unknown `type`, a missing required field) is logged and ignored.

### Host → editor

```js
{ type: "load",
  documentUrl: "/…/spread.designcraft",                // required
  fontUrls: ["/…/NotoSerifKR-Regular.ttf", …],         // default []
  spread: 0,                                           // 0-based spread to open on; default 0
  grid: { columns: 6, rows: 12, lineHeight: 22.0,      // the source map's grid
          textAreas: [[x0, y0, x1, y1], …],            // one per page (0-based), page coordinates, points
          firstPageTop: 180.0 },                       // optional: on page 1, "top" is below the heading
  frames: { "lead:6": { v: "line" }, "table:7": { v: "top" }, "image:4": {} },
                                                       // each movable frame's v as the source has it
  tools: true,                                         // default true; false: no tools panel
  toolTips: { selection: "선택 (V)", type: "글자 (T)" } } // optional: the tools' hover text
{ type: "showSpread", spread: 3 }
{ type: "setTool", tool: "type" }                      // "type" | "selection"
```

- `load` closes any open document, fetches the fonts and then the document, and opens it. A
  `load` sent while another is still fetching replaces it.
- `grid` is optional, but without it a dropped frame isn't snapped and no `frameMoved` is sent
  (a speech bubble or a `place:` box sends its own `frameMoved` either way: it isn't snapped to a
  grid).
  All four of `columns`, `rows`, `lineHeight` and `textAreas` must be there, or the grid is
  dropped.
- `frames[label].v == "line"` lets a lead box or table snap back to the line it sat at.
- `setTool` with any other tool is refused, silently.
- `tools` (default `true`) shows DesignCraft's own tools panel at the left, outside the rulers,
  holding only the selection tool (V) and the type tool (T), one column, the current one
  highlighted. A click on one is the same as `setTool` (a `tool` message follows). `false`
  leaves the pages alone, for a host that draws its own buttons and sends `setTool`.
- `toolTips` (optional, in either mode) words the tools panel's hover text: each key is a tool's
  id as `setTool` and `tool` name it (`selection`, `type`; in studio `selection`, `hand`,
  `zoom`), each value the text shown, as is, in place of the editor's own (its English name
  and shortcut, e.g. "Selection Tool (V)"; add the shortcut yourself if you want it). A tool not
  named keeps the editor's own; an unknown key, or a value that isn't a string, is ignored.

### Editor → host

```js
{ type: "ready" }                                      // once, when the app has started
{ type: "loaded", spreadCount: 12 }                    // after each load
{ type: "spread", spread: 3 }                          // the spread in view changed
{ type: "textEdited", story: "main", paragraph: 4, text: "고친 문단" }
{ type: "textEdited", story: "table:7", paragraph: 0, text: "…", cell: { table: 0, row: 1, col: 2 } }
{ type: "frameMoved", label: "image:4", col: 1, width: 3, lines: 8, v: "top" }
{ type: "frameMoved", label: "table:7", col: 2, width: 4, v: "middle" }
{ type: "contentMoved", label: "image:4", page: 0,
  frame:   { x: 56.7, y: 80.2, width: 220.0, height: 160.0 },
  content: { x: 30.1, y: 60.0, width: 300.0, height: 225.0 } }
{ type: "formulaSelected", label: "math:3:0:1", rect: { x: 120, y: 64.5, width: 48, height: 30 } }
{ type: "unusedKey", key: "ArrowRight" }               // an arrow with nothing to move
{ type: "spreads", count: 13 }                         // text reflowed onto a new page, or back
{ type: "tool", tool: "type" }                         // the tool changed
{ type: "rejected", reason: "paragraphs" }             // an edit the editor undid
{ type: "error", message: "…" }
```

- **`loaded`** comes after the document opened; the editor then shows `spread` (clamped to the
  last one). A `spread` message follows when that isn't the spread first in view.
- **`textEdited`**: `story` is `"main"` or `"heading"` (the frames designcraft_rb labels
  `story:main` / `story:heading`), or a lead box's or table's frame label (`lead:6`,
  `table:7`). `paragraph` is the 0-based paragraph in that story, or in the cell. `cell.table`
  is the table's place among its story's tables, in text order. `text` is the paragraph's plain
  text as it is now; the host diffs it against what it rendered, and keeps its own inline marks.
  It is sent when the caret leaves the paragraph, or 1 s after the last change.
- **`frameMoved`** is sent on drop, already snapped: `col` is 1-based, `width` in columns,
  `lines` in body lines (a table has none: its height is its content's), and `v` one of
  `"line"`, `"top"`, `"middle"`, `"bottom"` (an image is never `"line"`). A frame dropped on
  another spread goes back to its own page first.
- `frameMoved` for a speech bubble (label `bubble:…`): `{label, page, rect: {x, y, width, height}}`
  in points, in the coordinates of the 0-based page the bubble was on before the move; not snapped
  to the grid (no `col`/`width`/`v`).
- `frameMoved` for a `place:` box (below) has the bubble's shape, for a move or a resize alike:

  ```js
  { type: "frameMoved", label: "place:barcode", page: 0,
    rect: { x: 320.5, y: 540.0, width: 120.0, height: 80.0 } }
  ```
- **`place:` boxes.** designcraft_rb labels the boxes a reader may place on a book cover's back
  page `place:<name>` (`place:text_0`, `place:image_1`, `place:qrcode`, `place:barcode`): a
  frame, or a group (the ISBN barcode and its digits) that moves as one, its children locked. It
  is moved and resized freely, as a bubble is (the selection tool's drag, its handles, the
  arrows), not snapped, and reported on drop as above; a box dropped on another spread goes back
  to its own first. Nothing else about it changes: not rotated, sheared, flipped or copied,
  its picture doesn't move inside it (no `contentMoved`; content moves are `rejected`), and its
  text isn't a story the host knows (a text edit in it is `rejected` `"story"`). In 교정/교열 it
  behaves exactly as a bubble; it's also the one thing studio mode lets move (below).
- **`contentMoved`** is sent when the picture inside an image frame (label `image:…`) or a
  picture book page's picture frame (label `picture:…`, below) moved or was scaled and the frame
  itself didn't: by the content grabber (the circle in the frame's
  middle) or the handles of the content it selects, by an arrow on the selected content, or by
  Object › Fitting (Fill Frame Proportionally, Fit Content Proportionally, Fit Content to Frame,
  Center Content, by their shortcuts: there's no menu; Fit Frame to Content is refused). It
  comes when the drag ends, as `frameMoved` does, and nothing is snapped. `page` is the frame's
  0-based page; `frame` is the frame's bounds and `content` the whole placed picture's,
  including the part the frame crops away, both `{x, y, width, height}` in points in that
  page's coordinates (as a bubble's `rect`). The editor converts nothing: the host derives the
  zoom and the offset from the two rects. The picture may be scaled unevenly (Fit Content to
  Frame, or the content handles); `content` is what's there, and the host normalises it. It
  may not be rotated, sheared or flipped: that is `rejected` (`"change"`).
  A frame that moved or was resized in the same change is reported only as `frameMoved`, even
  when its picture changed with it (a frame resized with its content, or one that refits its
  picture as it resizes); the host lays the picture out again as after any `frameMoved`. Undo
  is a change like any other: undoing a content move sends `contentMoved` with the rects as
  they are again. A `textEdited` still pending for the paragraph being typed in is sent first.
  Only image and picture frames: a picture moved inside any other frame (a table's, a lead
  box's, a bubble, an unlabelled one) is `rejected` as before.
- **Picture book pages (`picture:…`).** designcraft_rb labels a picture book page's (or a
  pastedown's) full-page picture frame `picture:<n>`. The frame stays where the page puts it:
  it is never moved or resized, and never sends `frameMoved` (a move or resize that reaches it
  anyway, e.g. with the frame selected by a Shift-click, is undone as `rejected` `"change"`;
  an arrow with only the frame selected is an `unusedKey`). Its picture moves and scales as an
  image frame's does, and comes back as `contentMoved` with the `picture:<n>` label, the same
  shape. A press on the picture with the selection tool selects its content first
  (`DesignApp::embed_press`), so a drag anywhere on it moves the picture, not the frame. A
  speech bubble over the picture keeps the press: on something in front of the picture (a
  bubble), a selected picture's content is deselected before the tool sees the press, so the
  picture's content grabber (in the page's middle) and its handles don't take it, and the
  bubble moves as before. A press where there's nothing (past the page) leaves the selection
  alone, so the picture's handles there still scale it. A locked item in front of the picture
  still takes the press, as before.
- **`formulaSelected`** is sent on a primary press, with either tool, on a typeset formula: an
  inline anchored object whose label starts with `math:` (designcraft_rb's labels). `label` is
  that label. `rect` is the formula's box in CSS pixels relative to the embed's viewport (the
  iframe's top-left corner; add the iframe's `getBoundingClientRect()` for the host page). The
  click doesn't place a caret or select anything, and the rest of its drag and its release are
  ignored. Any other object (an image, an unlabelled one) is clicked as before, and nothing is
  sent; so is an object in a table cell or a footnote, which isn't searched. Each press sends
  one `formulaSelected` (a double-click sends two). A `textEdited` still pending for the
  paragraph being typed in is sent first, so the host has the text before the formula. Panning
  or zooming afterwards isn't reported, so the rect is only good until then.
  Typing over a formula isn't blocked in the embed: its mark is text, and deleting or typing
  over it reaches the host as a `textEdited`; the host refuses one that changes a formula's mark.
- **`unusedKey`** is sent when an arrow with no modifiers reaches the pages and has nothing it
  can move: `key` is its DOM name (`ArrowLeft`, `ArrowRight`, `ArrowUp`, `ArrowDown`), and each
  repeat of a held key is sent too. An arrow can move the caret or selection under the type tool
  (even where it can't go further), and, under the selection tool, a selected frame that isn't
  locked: a labelled one but a picture book's `picture:` frame, which comes back as
  `frameMoved`; or, with an image or picture frame's content selected (by its content grabber,
  or a press on a picture book's picture), the picture, 1 pt inside the frame, which comes back
  as `contentMoved`. Anything else is sent: nothing selected, the type tool with no caret, only
  locked frames or a `picture:` frame selected (a click on body text selects its frame,
  locked), and content selected in any frame but an image's or picture's. The key then does nothing in the editor. It isn't sent while a
  menu or dialog is open, or with no document loaded.
- **`tool`** comes for any change, including one the host asked for with `setTool`, the V and
  T keys, and a double-click into text.
- **`rejected`** reasons: `"paragraphs"` (a paragraph was added or removed, e.g. Return or a
  delete across paragraphs), `"story"` (text changed in a story the host doesn't know),
  `"change"` (anything other than text, moving labelled frames and moving or scaling the
  picture inside an image or picture frame: e.g. a frame or its picture rotated, sheared or
  flipped, a `picture:` frame moved or resized, or a picture moved inside a table's, lead box's
  or unlabelled frame).
- **`error`**: a font or the document couldn't be fetched (`<url>: HTTP 404`), or the document
  didn't open. A failed font fails the whole `load`.

### After a save

The editor doesn't save. When the host has saved an edit and laid the unit out again, it sends
`load` again with the new document and grid, and the **same `spread`**, so the reader stays where
they were.

## Studio mode (디자인수정)

`load` with `mode: "studio"` opens the editor as book_write's design studio: the full interface
over several documents, as tabs, where only paragraph-style definitions may change.

```js
{ type: "load", mode: "studio",                        // "proofread" (the default) is 교정/교열 above
  documents: [{ name: "본문", url: "/…/body.designcraft", editable: true },
              { name: "표지", url: "/…/cover.designcraft", editable: false }],
  fontUrls: [ … ],                                     // as above
  spread: 0,                                           // in the first document
  chrome: true,                                        // default true; false: only the pages (below)
  tools: false,                                        // without chrome: default false; true: a tools panel
  toolTips: { hand: "손 (H)" } }                        // optional, as in 교정/교열
```

- **`documents`** are opened in order, one tab each, and the first is made active. `url` is
  required; `name` defaults to the URL's file name without its extension, and `editable` to
  `false`. Without `documents`, `documentUrl` opens as one editable document. An empty list, or
  a document without a `url`, makes the message unreadable (ignored).
- Each `load` — the first, one after a save, or one to take changes back (되돌리기) — closes
  every open document and opens the ones it lists. The styles as they open are what each later
  `styleChanged` compares against (`before`). `grid` and `frames` aren't used.
- **`loaded`** lists each document's spread count, in tab order, and the first's as
  `spreadCount`:

  ```js
  { type: "loaded", documents: [{ name: "본문", spreadCount: 287 }, { name: "표지", spreadCount: 1 }],
    spreadCount: 287 }
  ```

- **`styleChanged`** is sent for each paragraph style whose definition changed, as soon as it
  changes (including by Undo):

  ```js
  { type: "styleChanged", document: "본문", name: "Body",
    before: { … },                                    // the definition as loaded (null: none)
    after: { … } }                                    // the definition now (equal to before when undone back)
  ```

  `before` and `after` are the style's stored definition (`paragraph_styles` in `embed.rs`), as
  the host diffs them against the design it rendered.
- `spread`, `spreads`, `tool`, `rejected` and `error` are sent as in 교정/교열, for the active
  tab; `frameMoved` only for a `place:` box (its `rect` shape, above); `textEdited`,
  `formulaSelected` and `unusedKey` are not.
- **`paragraphSelected`** (only with `chrome: false`, below) names the paragraph style under a
  click:

  ```js
  { type: "paragraphSelected", document: "본문", name: "Body" }   // name: null where there's no text
  ```

### What studio allows

- **The full interface:** menus (without File), panels, rulers, guides, frame edges, the task
  bar, the document tabs. View toggles, zooming and navigation work; dialogs, loading styles,
  saving, exporting, opening and screen modes are refused.
- **Every command that leaves the undo history alone** runs — queries (`font.list`, the style
  and preflight lists …), view, selection and navigation — but those in `STUDIO_REFUSED`:
  `file.*` (open, close, new, save, export, print, package; switching tabs with `file.activate`
  stays), `book.*`, `app.*`, `prefs.*`, `text.*`, opening or changing libraries, colour
  settings, font folders, swatch and snippet files, the conveyor and Data Merge's preview. A
  live preview (`edit.preview`) runs only a command studio allows.
- **The tabs** are titled by the documents' `name`s, and loading (which locks every item)
  doesn't mark them modified.
- **Three tools:** selection, hand and zoom, the only ones the tools panel shows (without the
  fill/stroke proxy). Nothing on the page is typed or drawn, and every item in every document
  is locked, but the `place:` boxes.
- **`place:` boxes move.** A `place:` frame or group (above) is left unlocked, in every
  document, editable or not (the label is the host's opt-in): the selection tool drags it,
  its handles resize it, the arrows nudge it, and on drop it's reported as `frameMoved` with its
  `rect` in the coordinates of its 0-based page, as in 교정/교열. Undo and Redo report it again.
  `transform.move` and `transform.resize` run for this (`STUDIO_MOVES`), but not as a copy
  (Alt-drag) or on the content (the content grabber, a resize that scales what's inside); a
  move or resize of anything else (a locked frame, a `place:` group's child) changes nothing
  and leaves no undo step, and the backstop undoes one that gets through. A `place:` box
  rotated, sheared or flipped, or changed any other way, is `rejected` (`"change"`).
- **Frames, never their content.** Studio's selection tool has no content grabber (none is
  shown, selected or hovered), a double-click doesn't go into a frame, and a press on a frame's
  picture takes the frame (`ToolContext::content` false, from `DesignApp::view_info`). So a
  `place:image_…` box holding a photo drags by any point of it, its centre too, whether it was
  selected or not, its handles resize the frame, and the picture moves with the frame, where it
  sat in it. Its content can't be selected with the pointer; if it is selected some other way
  (`selection.set` with `content`), a press on it selects the frame again. 교정/교열's image and
  picture frames are as before (their content grabber, `contentMoved`).
- **Paragraph-style edits only,** through `style.paragraph.edit` with only the allow-listed
  attributes: characters `fontFamily`, `fontStyle`, `size`, `tracking`, `fill`; paragraph
  `align`, `leftIndent`, `rightIndent`, `firstLineIndent` (`STUDIO_CHARS` / `STUDIO_PARA`). No
  rename, `basedOn` or `nextStyle`, and no new or deleted styles. Text and objects can't change.
- **Only in editable documents.** In one the host didn't make editable (표지) the edit is
  refused before it commits.
- **The tabs are the host's.** They have no close button, and `file.close` / `file.openBytes`
  are refused from the interface; switching tabs works. A document opened any other way is
  treated as not editable.
- **A backstop**, as in 교정/교열: after every frame, anything else that changed in the active
  document (but a `place:` box's move or resize) is undone and reported as `rejected`
  (`"change"`).
- **Fonts not loaded:** changing `fontFamily` to a family the host didn't send in `fontUrls`
  isn't handled yet — the edit is accepted and reported, and the text shows in a fallback face.
  Send every font the studio offers.

### Without chrome (`chrome: false`)

book_write's 디자인수정 shows only the pages and edits the styles in its own settings column.
`load` with `mode: "studio"` and `chrome: false` opens the documents as above, but:

- **No chrome,** as in 교정/교열: menus, panels, document tabs, the task bar, guides, frame
  edges, the baseline grid, scrollbars and the context menu stay off (also after a load that
  follows one with the chrome), and the app-level filter is 교정/교열's (`ui_command_allowed`):
  panel, window, app and help ids and the view toggles that bring chrome back are refused;
  zooming, fitting and going to a page or spread stay. A later `load` without `chrome: false`
  brings the chrome back.
- **Rulers,** as in 교정/교열 (below): shown, display-only, in millimetres, each page from its own
  corner.
- **No style edits:** `style.paragraph.edit` is refused too, directly or as a live preview
  (`studio_bare_command_allowed`), so no `styleChanged` is sent. The host edits the style
  itself, lays the pages out again and sends `load` again.
- **Three tools,** as in studio: selection, hand and zoom (V, H and Z). No tools panel unless
  `load` has `tools: true` (the default here is `false`): then studio's three, alone at the
  left outside the rulers, one column, without the fill/stroke proxy, as 교정/교열's panel is
  drawn; a click on one is a `setTool` (a `tool` message follows), and `toolTips` words their
  hover text. The first document is the one shown (there are no tabs to switch).
- **Picking a paragraph:** a primary click on the page with the selection tool sends
  `paragraphSelected` with the active document's `name` and the paragraph style of the text
  under the pointer, or `name: null` where there's no text. Every item is locked, so the hit test
  is the embed's own (`DesignApp::embed_paragraph_at`, `Session::paragraph_at`): the frontmost
  text frame under the pointer whatever the locks (inside groups, past objects without text),
  else a text frame of the parent page showing there (running heads, folios), then the character
  there → its paragraph (in a table cell or footnote when it's in one) → its style. The click
  changes nothing: not the document, not the selection.
- **A `place:` box** takes the selection tool's press as the tool does anywhere: a drag on it
  moves it (or a handle resizes it) and sends only `frameMoved` on the drop, no
  `paragraphSelected`. A click on it (press and release without a drag) selects it, so its
  handles show, and still sends `paragraphSelected` for the text under the pointer, as a click
  anywhere else does (in a `place:text_…` box, its own paragraph's style). The host may ignore
  that one when it knows the box.

## Fonts

The host serves the book's fonts and lists them in `fontUrls`. The editor fetches each one and
adds its faces to the font database in memory (`FontDb::global().add_font`). A font that can't be
fetched (an HTTP error, the network) is skipped and logged; the rest, and the documents, still load. They stay for the
life of the page: a face whose family and style is already loaded is skipped (and logged), so
sending the same fonts with every `load` is cheap. If the document still uses a font the host
didn't send, the Find Font dialog is closed (there's no chrome to answer it in) and a warning is
logged; the text shows in a fallback face.

## What's locked, and why

The host's source is markdown; the editor's document is a rendering of it. Only edits the host
can write back to the source are allowed:

- **No chrome.** Menus, panels, document tabs, the task bar, guides, frame edges, the
  baseline grid, scrollbars and the context menu are off, from before the first `load`. Panel,
  window, app and help commands, and the view toggles that bring chrome back, are refused;
  zooming, fitting and going to a page or spread stay. The tools panel (`tools`, above) is the
  exception: only its two tools, without the fill/stroke proxy or the double-column chevron.
- **Rulers, display-only.** The rulers are the one piece of chrome shown (hidden only while the
  view is rotated). They measure in millimetres, each page from its own top-left corner (a
  right-hand page starts at 0): at load each document's units, ruler origin (page) and zero
  point ([0, 0]) are set directly, with no undo entry and no unsaved change. Nothing on them
  does anything: the corner takes no drag or double-click, no ruler menu opens, no guide is
  dragged out, and `view.zeroPoint`, `view.lockZeroPoint`, `view.rulers`, `guide.*`,
  `document.preferences` and `app.deleteAllGuides` are refused. Readouts that follow the units
  (tool-size and smart-guide labels, the page size) show millimetres too. A studio loaded with
  the chrome keeps the file's units and origin, and its rulers stay tools.
- **Two tools.** The type tool and the selection tool, the only ones the tools panel shows.
  Anything else (including the V/T keys reaching another tool) falls back to selection.
- **Text only.** The type tool types and deletes characters. Formatting, styles, swatches,
  fonts, tables, threading, cut, paste, save, export and the rest are refused (`DENIED` in
  `embed.rs`). Object › Fitting (`object.fit`) is the exception, but for Fit Frame to Content.
- **Unlabelled frames are locked.** Every item without a movable label (`image:<n>`,
  `lead:<n>`, `table:<n>`, `bubble:…`, `place:…`, `picture:<n>`) is locked on load. Labelled
  ones can be moved and resized, not rotated, sheared, flipped or re-cropped; but an image or picture
  frame's picture can be moved and scaled inside the unmoved frame (`contentMoved`), as long as
  it is only scaled and moved. A `picture:` frame is left unlocked only so its picture can
  move (a locked frame's content can't be grabbed): the frame itself never moves.
- **Dropped files are ignored.** The editor shows only the host's document.

### How it's enforced

- **The engine's command filter.** `Session::command_filter` is set to
  `embed::command_allowed`, so a refused command fails ("not available here") for every caller,
  tool previews included. The embed's own lock, snap and undo run past it
  (`Session::execute_trusted`).
- **A backstop.** After every frame, `embed_poll` compares the document with the last one it
  saw. Anything other than text in a known story without a paragraph added or removed, a
  labelled frame but a `picture:` one moved, an image or picture frame's picture moved or
  scaled (no rotation, shear or flip), or reflow, is undone and reported as `rejected`.
- **Reflow is allowed.** Smart Text Reflow may add or remove pages and the main story's frames
  as text grows or shrinks; the new frames are locked, and `spreads` reports the new count.
- **One undo step.** The snap after a drop, and the lock on reflowed frames, fold into the
  user's own undo step, so Undo takes the edit and what the embed did about it back together.
  The undo itself is a change like any other and is reported (a `textEdited` or `frameMoved`).
