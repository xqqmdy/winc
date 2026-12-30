//! Offscreen preview, editing gestures, and local file cards for JSON Canvas.

use super::*;
use crate::app::preview::canvas::{Action, Material, NewCard, Pick, anchor};
use winc_preview::canvas::{Canvas, Content, Side};
use winit::event::MouseButton;

const BOARD: &str = r##"{
  "nodes": [
    {"id":"note","type":"text","text":"# Heading","x":0,"y":0,"width":240,"height":130},
    {"id":"file","type":"file","file":"old/folder/Note.md","x":360,"y":0,"width":240,"height":130},
    {"id":"picture","type":"file","file":"example.svg","x":0,"y":250,"width":240,"height":140}
  ],
  "edges": []
}"##;

fn click(app: &mut App, rect: cpui_render::Rect) {
    app.on_mouse_move(rect.x + rect.w / 2., rect.y + rect.h / 2.);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_up(MouseButton::Left);
    paint(app);
}

fn drag(app: &mut App, start: (f32, f32), end: (f32, f32)) {
    app.on_mouse_move(start.0, start.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(end.0, end.1);
    paint(app);
    app.on_mouse_up(MouseButton::Left);
    paint(app);
}

fn button(app: &App, target: Action) -> cpui_render::Rect {
    app.preview
        .canvas
        .buttons
        .iter()
        .find(|(_, action)| action == &target)
        .unwrap()
        .0
}

fn card(app: &App, target: &str) -> cpui_render::Rect {
    app.preview
        .canvas
        .cards
        .iter()
        .find(|(_, id)| id == target)
        .unwrap()
        .0
}

#[test]
fn json_canvas_previews_files_and_round_trips_canvas_gestures() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".obsidian")).unwrap();
    std::fs::create_dir(dir.path().join("folder")).unwrap();
    std::fs::write(dir.path().join("folder/Note.md"), "## Local note").unwrap();
    std::fs::write(dir.path().join("example.svg"), r#"<svg width="100" height="60" xmlns="http://www.w3.org/2000/svg"><rect width="100" height="60" fill="red"/></svg>"#).unwrap();
    let path = dir.path().join("folder/Board.canvas");
    std::fs::write(&path, BOARD).unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Preview);
    paint(&mut app);

    assert_eq!(app.preview.canvas.cards.len(), 3);
    assert!(matches!(
        app.preview.canvas.assets["old/folder/Note.md"]
            .as_ref()
            .unwrap()
            .material,
        Material::Note(_)
    ));
    assert!(matches!(
        app.preview.canvas.assets["example.svg"]
            .as_ref()
            .unwrap()
            .material,
        Material::Image(_)
    ));

    let node = card(&app, "note");
    let start = (node.x + node.w / 2., node.y + node.h / 2.);
    app.on_mouse_move(start.0, start.1);
    app.on_mouse_down(MouseButton::Left);
    app.on_mouse_move(start.0 + 30., start.1 + 16.);
    app.on_mouse_up(MouseButton::Left);
    paint(&mut app);
    assert!(
        app.preview.canvas.canvas().unwrap().nodes[0].rect[0] > 0.0,
        "{:?}",
        app.preview.canvas.picked
    );
    assert!(app.editor.active().unwrap().is_dirty());

    let node = card(&app, "note");
    let old = app.preview.canvas.canvas().unwrap().nodes[0].rect;
    drag(
        &mut app,
        (node.x - 2., node.y + 20.),
        (node.x - 26., node.y + 20.),
    );
    let left = app.preview.canvas.canvas().unwrap().nodes[0].rect;
    assert!(left[0] < old[0] && left[2] > old[2]);
    assert_eq!(left[0] + left[2], old[0] + old[2]);
    assert_eq!([left[1], left[3]], [old[1], old[3]]);

    let node = card(&app, "note");
    drag(
        &mut app,
        (node.right() - 2., node.y + 2.),
        (node.right() + 18., node.y - 14.),
    );
    let corner = app.preview.canvas.canvas().unwrap().nodes[0].rect;
    assert!(corner[1] < left[1] && corner[2] > left[2] && corner[3] > left[3]);
    assert_eq!(corner[1] + corner[3], left[1] + left[3]);

    let node = card(&app, "note");
    let file = card(&app, "file");
    let start = anchor(node, Side::Right).0;
    let end = (file.x - 3., file.y + 20.);
    drag(
        &mut app,
        start,
        (file.x + file.w / 2., file.y + file.h / 2.),
    );
    assert!(app.preview.canvas.canvas().unwrap().edges.is_empty());
    drag(&mut app, start, end);
    let canvas = app.preview.canvas.canvas().unwrap();
    assert_eq!(canvas.edges.len(), 1);
    assert_eq!(canvas.edges[0].nodes, [0, 1]);
    assert_eq!(canvas.edges[0].sides, [Some(Side::Right), Some(Side::Left)]);
    assert!(matches!(app.preview.canvas.picked, Some(Pick::Edge(_))));
    let delete = button(&app, Action::Delete);
    click(&mut app, delete);
    assert!(app.preview.canvas.canvas().unwrap().edges.is_empty());

    let add = button(&app, Action::Add(NewCard::Text));
    click(&mut app, add);
    app.bars
        .goto_input
        .as_mut()
        .unwrap()
        .set_text(r"**New**\nparagraph");
    app.submit_prompt();
    paint(&mut app);
    assert!(
        matches!(&app.preview.canvas.canvas().unwrap().nodes[3].content, Content::Text(s) if s == "**New**\nparagraph")
    );
    let text_id = app.preview.canvas.canvas().unwrap().nodes[3].id.clone();
    let rect = card(&app, &text_id);
    click(&mut app, rect);
    click(&mut app, rect);
    assert_eq!(app.focus, Focus::CanvasText);
    assert!(app.bars.goto_input.is_none());
    assert!(app.preview.canvas.inline.as_ref().unwrap().hit.w > 0.);
    app.edit_field(|f| {
        f.select_all();
        false
    });
    app.on_ime(winit::event::Ime::Commit("Changed".into()));
    let enter = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter);
    assert!(app.canvas_text_key(&enter, false));
    app.on_ime(winit::event::Ime::Preedit("zhong".into(), Some((0, 5))));
    assert!(app.canvas_text_key(&enter, false));
    app.on_ime(winit::event::Ime::Commit("中文".into()));
    assert!(app.canvas_text_key(&enter, true));
    paint(&mut app);
    assert_eq!(app.focus, Focus::Editor);
    assert!(app.preview.canvas.inline.is_none());
    assert!(
        matches!(&app.preview.canvas.canvas().unwrap().nodes[3].content, Content::Text(s) if s == "Changed\n中文")
    );

    app.run(winc_editor::Command::Undo);
    paint(&mut app);
    assert!(
        matches!(&app.preview.canvas.canvas().unwrap().nodes[3].content, Content::Text(s) if s == "**New**\nparagraph")
    );
    let delete = button(&app, Action::Delete);
    click(&mut app, delete);
    app.set_preview_mode(PreviewMode::Source);
    paint(&mut app);
    assert_eq!(Canvas::parse(&doc_text(&app)).unwrap().nodes.len(), 3);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), BOARD);
    app.set_preview_mode(PreviewMode::Preview);
    paint(&mut app);
    app.save_active();
    let saved = Canvas::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(saved.nodes[0].rect[0] > 0.0);
    assert_eq!(saved.nodes.len(), 3);
    assert!(saved.edges.is_empty());
}

#[test]
fn inline_canvas_text_cancels_on_escape_and_saves_with_document() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Board.canvas");
    std::fs::write(&path, BOARD).unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Split);
    paint(&mut app);
    let note = card(&app, "note");
    click(&mut app, note);
    click(&mut app, note);
    assert_eq!(app.focus, Focus::CanvasText);
    app.on_ime(winit::event::Ime::Commit("discarded".into()));
    assert!(app.canvas_text_key(
        &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape),
        false
    ));
    assert_eq!(doc_text(&app), BOARD);

    paint(&mut app);
    let edit = button(&app, Action::Edit);
    click(&mut app, edit);
    app.edit_field(|f| {
        f.select_all();
        false
    });
    app.on_ime(winit::event::Ime::Commit("第一行\n第二行".into()));
    app.save_active();
    paint(&mut app);
    assert_eq!(app.focus, Focus::Editor);
    assert!(
        matches!(&Canvas::parse(&doc_text(&app)).unwrap().nodes[0].content,
        Content::Text(s) if s == "第一行\n第二行")
    );
}

#[test]
fn canvas_only_draws_the_hovered_edge_port_even_for_selected_cards() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Board.canvas");
    std::fs::write(&path, BOARD).unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Preview);
    paint(&mut app);
    let note = card(&app, "note");
    let dot_edge = |app: &App, side| {
        let ((x, y), (nx, ny)) = anchor(note, side);
        let renderer = app.frame.renderer.as_ref().unwrap();
        let image = renderer.snapshot().unwrap();
        let scale = renderer.scale();
        image.pixels[((y + ny * 2.) * scale) as usize * image.width as usize
            + ((x + nx * 2.) * scale) as usize]
    };
    let ports = |app: &App| {
        [Side::Top, Side::Right, Side::Bottom, Side::Left].map(|side| dot_edge(app, side))
    };

    app.pointer.cursor_inside = true;
    app.on_mouse_move(note.right() + 30., note.y + note.h / 2.);
    paint(&mut app);
    let hidden = ports(&app);

    click(&mut app, note);
    assert_eq!(app.preview.canvas.picked, Some(Pick::Node("note".into())));
    assert_eq!(ports(&app), hidden);

    app.on_mouse_move(note.right() + 3., note.y + 20.);
    paint(&mut app);
    let right = ports(&app);
    assert_ne!(right[1], hidden[1]);
    assert_eq!(
        [right[0], right[2], right[3]],
        [hidden[0], hidden[2], hidden[3]]
    );

    app.on_mouse_move(note.x + 20., note.y - 3.);
    paint(&mut app);
    let top = ports(&app);
    assert_ne!(top[0], hidden[0]);
    assert_eq!(top[1..], hidden[1..]);

    app.cursor_left();
    paint(&mut app);
    assert_eq!(ports(&app), hidden);
}

#[test]
fn markerless_canvas_resolves_an_ancestor_attachment_with_an_old_prefix() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(".jj")).unwrap();
    let notes = dir.path().join("notes");
    let parent = notes.join("public/category");
    let attachments = notes.join("public/_attachments/category");
    std::fs::create_dir_all(&parent).unwrap();
    std::fs::create_dir_all(&attachments).unwrap();
    let image = attachments.join("local.svg");
    std::fs::write(
        &image,
        r#"<svg width="8" height="8" xmlns="http://www.w3.org/2000/svg"><rect width="8" height="8" fill="red"/></svg>"#,
    )
    .unwrap();
    let path = parent.join("Board.canvas");
    let name = "Past vault/_attachments/category/local.svg";
    std::fs::write(&path, BOARD.replace("example.svg", name)).unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Preview);
    paint(&mut app);
    assert!(!notes.join(".obsidian").exists());
    let asset = app.preview.canvas.assets[name].as_ref().unwrap();
    assert_eq!(asset.path, image.canonicalize().unwrap());
    assert!(matches!(asset.material, Material::Image(_)));
}

#[test]
fn wheel_scrolls_overflowing_card_bodies_without_moving_the_board_until_the_limit() {
    use winit::dpi::PhysicalPosition;
    use winit::event::{MouseScrollDelta, TouchPhase};
    use winit::keyboard::ModifiersState;

    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("folder")).unwrap();
    std::fs::create_dir(dir.path().join(".obsidian")).unwrap();
    let note = "Long line to scroll within the node.

"
    .repeat(30);
    std::fs::write(dir.path().join("folder/Note.md"), &note).unwrap();
    let path = dir.path().join("Board.canvas");
    std::fs::write(
        &path,
        BOARD.replace("# Heading", &note.replace('\n', r"\n")),
    )
    .unwrap();
    let mut app = app_with(&path, false);
    app.set_preview_mode(PreviewMode::Preview);
    paint(&mut app);

    let origin = app.preview.canvas.origin;
    let wheel = |dy| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., dy));
    for id in ["note", "file"] {
        let scroll = &app.preview.canvas.scroll[id];
        assert!(scroll.limit > 0.);
        let body = scroll.hit;
        app.on_mouse_move(body.x + body.w / 2., body.y + body.h / 2.);
        app.on_wheel_event(wheel(-42.), TouchPhase::Moved);
        paint(&mut app);
        assert!(app.preview.canvas.scroll[id].offset > 0.);
        assert_eq!(app.preview.canvas.origin, origin);
    }
    let rect = card(&app, "file");
    app.on_mouse_move(rect.x + rect.w / 2., rect.y + 15.);
    app.on_wheel_event(wheel(-16.), TouchPhase::Moved);
    paint(&mut app);
    assert!(
        app.preview.canvas.origin.1 < origin.1,
        "The title is not scrollable"
    );

    let clipped = app.preview.canvas.scroll["note"].hit;
    app.on_mouse_move(clipped.x + clipped.w / 2., clipped.y + clipped.h / 2.);
    let origin = app.preview.canvas.origin;
    app.on_wheel_event(wheel(-5000.), TouchPhase::Moved);
    let scroll = &app.preview.canvas.scroll["note"];
    assert_eq!(scroll.offset, scroll.limit);
    assert!(app.preview.canvas.origin.1 < origin.1);
    let zoom = app.preview.canvas.zoom;
    app.pointer.modifiers = ModifiersState::CONTROL;
    app.on_wheel_event(wheel(25.), TouchPhase::Moved);
    assert!(app.preview.canvas.zoom > zoom);
}
