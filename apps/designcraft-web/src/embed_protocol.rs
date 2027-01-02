//! book_write ⇄ embedded editor messages (EMBED.md): parsing the host's, writing the editor's.

use designcraft_ui_egui::embed::{DocConfig, EmbedConfig, EmbedEvent, EmbedMode, Grid};
use serde_json::{Value, json};

#[derive(Debug)]
pub enum HostMessage {
    /// 교정/교열: one document.
    Load {
        document_url: String,
        font_urls: Vec<String>,
        spread: usize,
        config: EmbedConfig,
    },
    /// Studio: the documents' URLs, in tab order; `config.documents` has their names and
    /// editability in the same order.
    LoadStudio {
        document_urls: Vec<String>,
        font_urls: Vec<String>,
        spread: usize,
        config: EmbedConfig,
    },
    ShowSpread(usize),
    SetTool(String),
}

/// A host message, or None for anything that isn't one (unknown type or mode, missing field).
pub fn parse(v: &Value) -> Option<HostMessage> {
    match v.get("type")?.as_str()? {
        "load" => parse_load(v),
        "showSpread" => Some(HostMessage::ShowSpread(v.get("spread")?.as_u64()? as usize)),
        "setTool" => Some(HostMessage::SetTool(v.get("tool")?.as_str()?.to_string())),
        _ => None,
    }
}

fn parse_load(v: &Value) -> Option<HostMessage> {
    let mode = match v.get("mode").and_then(Value::as_str) {
        None | Some("proofread") => EmbedMode::Proofread,
        Some("studio") => EmbedMode::Studio,
        Some(_) => return None,
    };
    let font_urls =
        v.get("fontUrls").and_then(Value::as_array).map(|a| a.iter().filter_map(|u| u.as_str().map(String::from)).collect()).unwrap_or_default();
    let spread = v.get("spread").and_then(Value::as_u64).unwrap_or(0) as usize;
    let config = EmbedConfig {
        mode,
        grid: v.get("grid").and_then(Grid::from_json),
        frames: v
            .get("frames")
            .and_then(Value::as_object)
            .map(|m| m.iter().map(|(k, f)| (k.clone(), f.get("v").and_then(Value::as_str).unwrap_or("").to_string())).collect())
            .unwrap_or_default(),
        // The tools panel: 교정/교열's unless the host says not; a studio's (without chrome) only when asked.
        tools: v.get("tools").and_then(Value::as_bool).unwrap_or(mode == EmbedMode::Proofread),
        // The host's hover text per tool id; anything that isn't a string is left out.
        tool_tips: v
            .get("toolTips")
            .and_then(Value::as_object)
            .map(|m| m.iter().filter_map(|(k, t)| Some((k.clone(), t.as_str()?.to_string()))).collect())
            .unwrap_or_default(),
        ..Default::default()
    };
    if mode == EmbedMode::Proofread {
        return Some(HostMessage::Load { document_url: v.get("documentUrl")?.as_str()?.to_string(), font_urls, spread, config });
    }
    // Studio: `documents`, or just `documentUrl` as one editable document.
    let documents: Vec<(String, DocConfig)> = match v.get("documents") {
        Some(docs) => docs
            .as_array()?
            .iter()
            .map(|d| {
                let url = d.get("url")?.as_str()?.to_string();
                let name = d.get("name").and_then(Value::as_str).map_or_else(|| file_stem(&url), String::from);
                let editable = d.get("editable").and_then(Value::as_bool).unwrap_or(false);
                Some((url, DocConfig { name, editable }))
            })
            .collect::<Option<_>>()?,
        None => {
            let url = v.get("documentUrl")?.as_str()?.to_string();
            let name = file_stem(&url);
            vec![(url, DocConfig { name, editable: true })]
        }
    };
    if documents.is_empty() {
        return None;
    }
    let (document_urls, docs): (Vec<String>, Vec<DocConfig>) = documents.into_iter().unzip();
    let chrome = v.get("chrome").and_then(Value::as_bool).unwrap_or(true);
    Some(HostMessage::LoadStudio { document_urls, font_urls, spread, config: EmbedConfig { documents: docs, chrome, ..config } })
}

/// A document's name from its URL: the file's name without query, fragment or extension
/// ("document" when there's none).
pub fn file_stem(url: &str) -> String {
    let file = url.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    let name = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    if name.is_empty() { "document".to_string() } else { name.to_string() }
}

/// Studio's `loaded`: each document's name and spread count, in tab order, and the first's
/// `spreadCount` as 교정/교열's `loaded` has it.
pub fn studio_loaded(documents: &[(String, usize)]) -> Value {
    json!({
        "type": "loaded",
        "documents": documents.iter().map(|(name, n)| json!({"name": name, "spreadCount": n})).collect::<Vec<_>>(),
        "spreadCount": documents.first().map_or(0, |d| d.1),
    })
}

/// Adds one fetched font with `add` (the font database's `add_font`), returning the faces added.
/// A font that couldn't be fetched (an HTTP error, the network) is skipped and logged, so the
/// rest of the load goes on; so is one that adds no faces (unparseable, or already loaded).
pub fn add_font(url: &str, fetched: Result<Vec<u8>, String>, add: impl FnOnce(Vec<u8>) -> usize) -> usize {
    match fetched {
        Ok(bytes) => {
            let added = add(bytes);
            if added == 0 {
                log::info!("embed: font {url} added no faces (unparseable or already loaded)");
            }
            added
        }
        Err(e) => {
            log::warn!("embed: skipped a font that couldn't be fetched: {e}");
            0
        }
    }
}

/// Sent once, when the app has started.
pub fn ready() -> Value {
    json!({"type": "ready"})
}

/// An editor event as the host reads it.
pub fn event(e: &EmbedEvent) -> Value {
    match e {
        EmbedEvent::Loaded { spread_count } => json!({"type": "loaded", "spreadCount": spread_count}),
        EmbedEvent::Spread(n) => json!({"type": "spread", "spread": n}),
        EmbedEvent::TextEdited { story, paragraph, text, cell } => {
            let mut m = json!({"type": "textEdited", "story": story, "paragraph": paragraph, "text": text});
            if let Some((table, row, col)) = cell {
                m["cell"] = json!({"table": table, "row": row, "col": col});
            }
            m
        }
        EmbedEvent::FrameMoved { label, placement: p } => {
            let mut m = json!({"type": "frameMoved", "label": label, "col": p.col, "width": p.width, "v": p.v});
            if let Some(lines) = p.lines {
                m["lines"] = json!(lines);
            }
            m
        }
        EmbedEvent::FreeMoved { label, page, rect: [x, y, width, height] } => {
            json!({"type": "frameMoved", "label": label, "page": page, "rect": {"x": x, "y": y, "width": width, "height": height}})
        }
        EmbedEvent::ContentMoved { label, page, frame, content } => {
            let rect = |[x, y, width, height]: [f64; 4]| json!({"x": x, "y": y, "width": width, "height": height});
            json!({"type": "contentMoved", "label": label, "page": page, "frame": rect(*frame), "content": rect(*content)})
        }
        EmbedEvent::Spreads(count) => json!({"type": "spreads", "count": count}),
        EmbedEvent::Tool(tool) => json!({"type": "tool", "tool": tool}),
        EmbedEvent::Rejected(reason) => json!({"type": "rejected", "reason": reason}),
        EmbedEvent::Error(message) => json!({"type": "error", "message": message}),
        EmbedEvent::StyleChanged { document, name, before, after } => {
            json!({"type": "styleChanged", "document": document, "name": name, "before": before, "after": after})
        }
        EmbedEvent::ParagraphSelected { document, name } => json!({"type": "paragraphSelected", "document": document, "name": name}),
        EmbedEvent::FormulaSelected { label, rect: [x, y, width, height] } => {
            json!({"type": "formulaSelected", "label": label, "rect": {"x": x, "y": y, "width": width, "height": height}})
        }
        EmbedEvent::UnusedKey(key) => json!({"type": "unusedKey", "key": key}),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_font_that_cant_be_fetched_is_skipped() {
        let mut added = Vec::new();
        let fonts = [("a.ttf", Ok(vec![1u8])), ("b.ttf", Err("b.ttf: HTTP 404".to_string())), ("c.ttf", Ok(vec![3u8, 3]))];
        let faces: usize = fonts
            .into_iter()
            .map(|(url, fetched)| {
                super::add_font(url, fetched, |bytes| {
                    added.push(bytes.len());
                    bytes.len()
                })
            })
            .sum();
        assert_eq!(faces, 3);
        assert_eq!(added, vec![1, 2], "the fonts either side of the failed one are added");
        assert_eq!(super::add_font("d.ttf", Ok(vec![]), |_| 0), 0, "a font that adds no faces is no error");
    }

    use super::*;
    use designcraft_ui_egui::embed::{DocConfig, EmbedMode, Placement};

    #[test]
    fn a_full_load_parses() {
        let m = parse(&json!({
            "type": "load",
            "documentUrl": "/b/1/spread.designcraft",
            "fontUrls": ["/f/a.ttf", "/f/b.ttf"],
            "spread": 2,
            "grid": {"columns": 6, "rows": 12, "lineHeight": 22.0, "textAreas": [[60, 100, 360, 580]], "firstPageTop": 180.0},
            "frames": {"lead:6": {"v": "line"}, "table:7": {"v": "top"}, "image:4": {}}
        }));
        let Some(HostMessage::Load { document_url, font_urls, spread, config }) = m else {
            panic!("not a load: {m:?}");
        };
        assert_eq!(document_url, "/b/1/spread.designcraft");
        assert_eq!(font_urls, vec!["/f/a.ttf".to_string(), "/f/b.ttf".to_string()]);
        assert_eq!(spread, 2);
        let grid = config.grid.unwrap_or_else(|| panic!("no grid"));
        assert_eq!((grid.columns, grid.rows, grid.line_height), (6, 12, 22.0));
        assert_eq!(grid.text_areas, vec![[60.0, 100.0, 360.0, 580.0]]);
        assert_eq!(grid.first_page_top, Some(180.0));
        assert_eq!(config.frames.get("lead:6").map(String::as_str), Some("line"));
        assert_eq!(config.frames.get("table:7").map(String::as_str), Some("top"));
        assert_eq!(config.frames.get("image:4").map(String::as_str), Some(""));
    }

    #[test]
    fn a_bare_load_defaults_fonts_spread_grid_and_frames() {
        let Some(HostMessage::Load { font_urls, spread, config, .. }) = parse(&json!({"type": "load", "documentUrl": "/d"})) else {
            panic!("not a load");
        };
        assert!(font_urls.is_empty() && spread == 0 && config.grid.is_none() && config.frames.is_empty());
    }

    #[test]
    fn a_load_without_a_document_url_is_none() {
        assert!(parse(&json!({"type": "load", "fontUrls": []})).is_none());
    }

    #[test]
    fn unknown_or_untyped_messages_are_none() {
        assert!(parse(&json!({"type": "explode"})).is_none());
        assert!(parse(&json!({"spread": 1})).is_none());
        assert!(parse(&json!("load")).is_none());
    }

    #[test]
    fn show_spread_and_set_tool() {
        assert!(matches!(parse(&json!({"type": "showSpread", "spread": 3})), Some(HostMessage::ShowSpread(3))));
        assert!(parse(&json!({"type": "showSpread"})).is_none());
        assert!(matches!(parse(&json!({"type": "setTool", "tool": "type"})), Some(HostMessage::SetTool(t)) if t == "type"));
        assert!(parse(&json!({"type": "setTool"})).is_none());
    }

    #[test]
    fn ready_message() {
        assert_eq!(ready(), json!({"type": "ready"}));
    }

    #[test]
    fn each_event_as_json() {
        assert_eq!(event(&EmbedEvent::Loaded { spread_count: 12 }), json!({"type": "loaded", "spreadCount": 12}));
        assert_eq!(event(&EmbedEvent::Spread(3)), json!({"type": "spread", "spread": 3}));
        assert_eq!(event(&EmbedEvent::Spreads(13)), json!({"type": "spreads", "count": 13}));
        assert_eq!(event(&EmbedEvent::Tool("type")), json!({"type": "tool", "tool": "type"}));
        assert_eq!(event(&EmbedEvent::Rejected("paragraphs")), json!({"type": "rejected", "reason": "paragraphs"}));
        assert_eq!(event(&EmbedEvent::Error("boom".into())), json!({"type": "error", "message": "boom"}));
        assert_eq!(event(&EmbedEvent::UnusedKey("ArrowRight")), json!({"type": "unusedKey", "key": "ArrowRight"}));
        let style = EmbedEvent::StyleChanged {
            document: "본문".into(),
            name: "Body".into(),
            before: json!({"name": "Body"}),
            after: json!({"name": "Body", "chars": {"size": 13.0}}),
        };
        assert_eq!(
            event(&style),
            json!({"type": "styleChanged", "document": "본문", "name": "Body", "before": {"name": "Body"}, "after": {"name": "Body", "chars": {"size": 13.0}}})
        );
    }

    #[test]
    fn paragraph_selected_names_the_style_or_null() {
        let picked = EmbedEvent::ParagraphSelected { document: "본문".into(), name: Some("Body".into()) };
        assert_eq!(event(&picked), json!({"type": "paragraphSelected", "document": "본문", "name": "Body"}));
        let none = EmbedEvent::ParagraphSelected { document: "본문".into(), name: None };
        assert_eq!(event(&none), json!({"type": "paragraphSelected", "document": "본문", "name": null}));
    }

    #[test]
    fn formula_selected_has_its_label_and_box() {
        let picked = EmbedEvent::FormulaSelected { label: "math:3:0:1".into(), rect: [120.0, 64.5, 48.0, 30.25] };
        assert_eq!(
            event(&picked),
            json!({"type": "formulaSelected", "label": "math:3:0:1", "rect": {"x": 120.0, "y": 64.5, "width": 48.0, "height": 30.25}})
        );
    }

    #[test]
    fn a_proofread_load_shows_the_tools_unless_told_not_to() {
        let tools = |extra: Value| {
            let mut m = json!({"type": "load", "documentUrl": "/b.designcraft"});
            if let (Some(o), Some(e)) = (m.as_object_mut(), extra.as_object()) {
                o.extend(e.clone());
            }
            match parse(&m) {
                Some(HostMessage::Load { config, .. }) => Some(config.tools),
                _ => None,
            }
        };
        assert_eq!(tools(json!({})), Some(true));
        assert_eq!(tools(json!({"tools": true})), Some(true));
        assert_eq!(tools(json!({"tools": false})), Some(false));
    }

    #[test]
    fn a_studio_load_shows_no_tools_panel_unless_asked() {
        let tools = |extra: Value| {
            let mut m = json!({"type": "load", "mode": "studio", "chrome": false, "documentUrl": "/b.designcraft"});
            if let (Some(o), Some(e)) = (m.as_object_mut(), extra.as_object()) {
                o.extend(e.clone());
            }
            match parse(&m) {
                Some(HostMessage::LoadStudio { config, .. }) => Some(config.tools),
                _ => None,
            }
        };
        assert_eq!(tools(json!({})), Some(false));
        assert_eq!(tools(json!({"tools": true})), Some(true));
        assert_eq!(tools(json!({"tools": false})), Some(false));
    }

    #[test]
    fn a_load_carries_the_hosts_tooltips_in_either_mode() {
        let tips = json!({"selection": "선택 (V)", "hand": "손", "zoom": 3, "nope": "무시"});
        let Some(HostMessage::Load { config, .. }) = parse(&json!({"type": "load", "documentUrl": "/d", "toolTips": tips.clone()})) else {
            panic!("not a load");
        };
        assert_eq!(config.tool_tips.get("selection").map(String::as_str), Some("선택 (V)"));
        assert_eq!(config.tool_tips.get("hand").map(String::as_str), Some("손"));
        assert!(!config.tool_tips.contains_key("zoom"), "not a string");
        let Some(HostMessage::LoadStudio { config, .. }) = parse(&json!({"type": "load", "mode": "studio", "documentUrl": "/d", "toolTips": tips}))
        else {
            panic!("not a studio load");
        };
        assert_eq!(config.tool_tips.get("hand").map(String::as_str), Some("손"));
        let Some(HostMessage::Load { config, .. }) = parse(&json!({"type": "load", "documentUrl": "/d"})) else {
            panic!("not a load");
        };
        assert!(config.tool_tips.is_empty(), "the editor's own");
    }

    #[test]
    fn a_studio_load_shows_the_chrome_unless_told_not_to() {
        let chrome = |extra: Value| {
            let mut m = json!({"type": "load", "mode": "studio", "documentUrl": "/b.designcraft"});
            if let (Some(o), Some(e)) = (m.as_object_mut(), extra.as_object()) {
                o.extend(e.clone());
            }
            match parse(&m) {
                Some(HostMessage::LoadStudio { config, .. }) => Some(config.chrome),
                _ => None,
            }
        };
        assert_eq!(chrome(json!({})), Some(true));
        assert_eq!(chrome(json!({"chrome": true})), Some(true));
        assert_eq!(chrome(json!({"chrome": false})), Some(false));
    }

    #[test]
    fn text_edited_with_and_without_a_cell() {
        let main = EmbedEvent::TextEdited { story: "main".into(), paragraph: 4, text: "고친 문단".into(), cell: None };
        assert_eq!(event(&main), json!({"type": "textEdited", "story": "main", "paragraph": 4, "text": "고친 문단"}));
        let cell = EmbedEvent::TextEdited { story: "table:7".into(), paragraph: 0, text: "x".into(), cell: Some((0, 1, 2)) };
        assert_eq!(
            event(&cell),
            json!({"type": "textEdited", "story": "table:7", "paragraph": 0, "text": "x", "cell": {"table": 0, "row": 1, "col": 2}})
        );
    }

    #[test]
    fn a_studio_load_parses_its_documents_in_order() {
        let m = parse(&json!({
            "type": "load",
            "mode": "studio",
            "documents": [{"name": "본문", "url": "a", "editable": true}, {"name": "표지", "url": "b", "editable": false}],
            "fontUrls": ["/f/a.ttf"],
            "spread": 1
        }));
        let Some(HostMessage::LoadStudio { document_urls, font_urls, spread, config }) = m else {
            panic!("not a studio load: {m:?}");
        };
        assert_eq!(document_urls, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(font_urls, vec!["/f/a.ttf".to_string()]);
        assert_eq!(spread, 1);
        assert_eq!(config.mode, EmbedMode::Studio);
        assert_eq!(config.documents, vec![DocConfig { name: "본문".into(), editable: true }, DocConfig { name: "표지".into(), editable: false }]);
    }

    #[test]
    fn a_studio_document_defaults_its_name_and_is_not_editable_unless_said() {
        let Some(HostMessage::LoadStudio { config, .. }) =
            parse(&json!({"type": "load", "mode": "studio", "documents": [{"url": "/b/1/cover.designcraft?v=2"}]}))
        else {
            panic!("not a studio load");
        };
        assert_eq!(config.documents, vec![DocConfig { name: "cover".into(), editable: false }]);
    }

    #[test]
    fn a_studio_load_with_only_a_document_url_has_one_editable_document() {
        let Some(HostMessage::LoadStudio { document_urls, config, .. }) =
            parse(&json!({"type": "load", "mode": "studio", "documentUrl": "/b/1/body.designcraft"}))
        else {
            panic!("not a studio load");
        };
        assert_eq!(document_urls, vec!["/b/1/body.designcraft".to_string()]);
        assert_eq!(config.documents, vec![DocConfig { name: "body".into(), editable: true }]);
    }

    #[test]
    fn a_studio_load_without_documents_or_with_a_document_lacking_a_url_is_none() {
        assert!(parse(&json!({"type": "load", "mode": "studio"})).is_none());
        assert!(parse(&json!({"type": "load", "mode": "studio", "documents": []})).is_none());
        assert!(parse(&json!({"type": "load", "mode": "studio", "documents": [{"url": "a"}, {"name": "표지"}]})).is_none());
    }

    #[test]
    fn the_old_single_document_url_is_one_editable_document_in_proofread() {
        let Some(HostMessage::Load { document_url, config, .. }) = parse(&json!({"type": "load", "documentUrl": "/d"})) else {
            panic!("not a load");
        };
        assert_eq!(document_url, "/d");
        assert_eq!(config.mode, EmbedMode::Proofread);
        let Some(HostMessage::Load { config, .. }) = parse(&json!({"type": "load", "mode": "proofread", "documentUrl": "/d"})) else {
            panic!("not a load");
        };
        assert_eq!(config.mode, EmbedMode::Proofread);
        assert!(parse(&json!({"type": "load", "mode": "draw", "documentUrl": "/d"})).is_none());
    }

    #[test]
    fn studio_loaded_reports_each_document_and_the_first_ones_spread_count() {
        assert_eq!(
            studio_loaded(&[("본문".into(), 287), ("표지".into(), 1)]),
            json!({"type": "loaded", "documents": [{"name": "본문", "spreadCount": 287}, {"name": "표지", "spreadCount": 1}], "spreadCount": 287})
        );
    }

    #[test]
    fn a_bubble_move_is_a_frame_moved_with_a_rect_and_page() {
        let e = EmbedEvent::FreeMoved { label: "bubble:7.0".into(), page: 1, rect: [120.0, 90.0, 140.5, 60.0] };
        assert_eq!(
            event(&e),
            json!({"type": "frameMoved", "label": "bubble:7.0", "page": 1, "rect": {"x": 120.0, "y": 90.0, "width": 140.5, "height": 60.0}})
        );
    }

    #[test]
    fn a_place_move_is_a_frame_moved_with_a_rect_and_page_as_a_bubbles() {
        let e = EmbedEvent::FreeMoved { label: "place:barcode".into(), page: 0, rect: [320.5, 540.0, 120.0, 80.0] };
        assert_eq!(
            event(&e),
            json!({"type": "frameMoved", "label": "place:barcode", "page": 0, "rect": {"x": 320.5, "y": 540.0, "width": 120.0, "height": 80.0}})
        );
    }

    #[test]
    fn a_content_move_names_the_frame_and_the_whole_graphic_on_its_page() {
        let e =
            EmbedEvent::ContentMoved { label: "image:4".into(), page: 0, frame: [56.7, 80.25, 220.0, 160.0], content: [30.5, 60.0, 300.0, 225.0] };
        assert_eq!(
            event(&e),
            json!({"type": "contentMoved", "label": "image:4", "page": 0,
                   "frame": {"x": 56.7, "y": 80.25, "width": 220.0, "height": 160.0},
                   "content": {"x": 30.5, "y": 60.0, "width": 300.0, "height": 225.0}})
        );
    }

    #[test]
    fn frame_moved_has_lines_except_for_a_table() {
        let image =
            EmbedEvent::FrameMoved { label: "image:4".into(), placement: Placement { col: 1, width: 3, lines: Some(8), v: "top", rect: [0.0; 4] } };
        assert_eq!(event(&image), json!({"type": "frameMoved", "label": "image:4", "col": 1, "width": 3, "lines": 8, "v": "top"}));
        let table =
            EmbedEvent::FrameMoved { label: "table:7".into(), placement: Placement { col: 2, width: 4, lines: None, v: "middle", rect: [0.0; 4] } };
        let j = event(&table);
        assert_eq!(j, json!({"type": "frameMoved", "label": "table:7", "col": 2, "width": 4, "v": "middle"}));
        assert!(j.get("lines").is_none());
    }
}
