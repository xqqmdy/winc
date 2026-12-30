//! Native node, connection and Markdown card drawing for JSON Canvas.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cpui_render::{Color, Font, Frame, Rect, Stroke, StrokeStyle};
use winc_i18n::t;
use winc_preview::canvas::{Content, Side};
use winc_theme::{PROSE_FONT, Palette};
use winc_typeset::{Colors, Cx, Env, Memo, Out};

use super::typeset_items::draw_typeset_items;
use crate::app::preview::canvas::{
    Action, CardScroll, Material, NewCard, Pick, ProseLayout, anchor, asset_key, markdown_card,
};
use crate::app::{App, Focus};
use crate::view::ellipsize;

type Point = (f32, f32);

fn hue(value: Option<&str>, fallback: Color) -> Color {
    Color::hex(match value {
        Some("1") => 0xef6669,
        Some("2") => 0xee9b62,
        Some("3") => 0xe4bd62,
        Some("4") => 0x5bc98f,
        Some("5") => 0x5cc8d4,
        Some("6") => 0x9a79ef,
        Some(hex) if hex.starts_with('#') && hex.len() == 7 => {
            let Ok(rgb) = u32::from_str_radix(&hex[1..], 16) else {
                return fallback;
            };
            rgb
        }
        _ => return fallback,
    })
}

fn curve(from: Rect, to: Rect, sides: [Option<Side>; 2]) -> [Point; 25] {
    let dx = (to.x + to.w / 2.) - (from.x + from.w / 2.);
    let dy = (to.y + to.h / 2.) - (from.y + from.h / 2.);
    let fallback = if dx.abs() >= dy.abs() {
        if dx >= 0. {
            [Side::Right, Side::Left]
        } else {
            [Side::Left, Side::Right]
        }
    } else if dy >= 0. {
        [Side::Bottom, Side::Top]
    } else {
        [Side::Top, Side::Bottom]
    };
    bezier(
        anchor(from, sides[0].unwrap_or(fallback[0])),
        anchor(to, sides[1].unwrap_or(fallback[1])),
    )
}

fn bezier((a, n): (Point, Point), (d, m): (Point, Point)) -> [Point; 25] {
    let bend = ((d.0 - a.0).hypot(d.1 - a.1) * 0.45).clamp(18.0, 320.0);
    let (b, c) = (
        (a.0 + n.0 * bend, a.1 + n.1 * bend),
        (d.0 + m.0 * bend, d.1 + m.1 * bend),
    );
    std::array::from_fn(|i| {
        let t = i as f32 / 24.;
        let u = 1. - t;
        let axis = |a: f32, b: f32, c: f32, d: f32| {
            u.powi(3) * a + 3. * u * u * t * b + 3. * u * t * t * c + t.powi(3) * d
        };
        (axis(a.0, b.0, c.0, d.0), axis(a.1, b.1, c.1, d.1))
    })
}

fn arrow(frame: &mut Frame<'_>, tip: Point, base: Point, size: f32, color: Color, clip: Rect) {
    let d = (tip.0 - base.0, tip.1 - base.1);
    let length = d.0.hypot(d.1);
    if length <= f32::EPSILON {
        return;
    }
    let d = (d.0 / length, d.1 / length);
    let a = (tip.0 - d.0 * size, tip.1 - d.1 * size);
    let b = (-d.1 * size * 0.45, d.0 * size * 0.45);
    frame.polygon(
        &[tip, (a.0 + b.0, a.1 + b.1), (a.0 - b.0, a.1 - b.1)],
        color,
        clip,
    );
}

fn label(frame: &mut Frame<'_>, area: Rect, clip: Rect, font: Font, text: &str, color: Color) {
    if area.w < 4.0 || area.h < 3.0 {
        return;
    }
    let text = ellipsize(frame, text, font.size, area.w);
    let metrics = frame.metrics(font);
    let baseline = area.y + (area.h + metrics.ascent - metrics.descent) / 2.;
    frame.text(font, (area.x, baseline), &text, color, clip);
}

pub(in crate::view) fn draw(app: &mut App, frame: &mut Frame<'_>, area: Rect) {
    if area.w <= 0. || area.h <= 0. {
        return;
    }
    let palette = app.palette.clone();
    let p = &*palette;
    let font = Font::ui(app.fonts.ui_small);
    let (tools, tool_height) = toolbar(frame, area, font);
    app.prepare_canvas(area, tool_height);
    frame.surface(area, p.editor_bg);
    let Some(Ok(canvas)) = app.preview.canvas.result.clone() else {
        if let Some(Err(reason)) = app.preview.canvas.result.as_ref() {
            label(frame, area.inset(16.0, 16.0), area, font, reason, p.error);
        }
        return;
    };
    let view = &app.preview.canvas;
    let zoom = view.zoom;
    let clip = Rect::new(
        area.x,
        area.y + tool_height,
        area.w,
        (area.h - tool_height).max(0.),
    );
    let picked = view.picked.clone();
    let wire = view.wire().cloned();
    let inline_id = view.inline.as_ref().map(|i| i.id.clone());
    let focused = app.focus == Focus::CanvasText;
    let read_only = app
        .editor
        .active()
        .is_none_or(|doc| doc.readonly_reason().is_some());
    let link_from = view.link_from.clone();
    let rects: Vec<_> = canvas
        .nodes
        .iter()
        .map(|node| view.rect(&node.id, node.rect))
        .collect();
    let order: Vec<_> = canvas
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| matches!(n.content, Content::Group(_)))
        .map(|(i, _)| i)
        .chain(
            canvas
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, n)| !matches!(n.content, Content::Group(_)))
                .map(|(i, _)| i),
        )
        .collect();
    let mut hits = Vec::new();
    let mut edge_hits = Vec::new();
    let mut visible_prose = HashSet::new();

    let radius = (9.0 * zoom).clamp(2., 12.);
    let card_font = Font::ui((14.0 * zoom).clamp(5., 56.));
    let content_height = (25.0 * zoom).clamp(12., 75.);
    let pad = (12.0 * zoom).clamp(3., 36.);
    for &i in &order {
        let n = &canvas.nodes[i];
        if !matches!(n.content, Content::Group(_)) {
            break;
        }
        let r = rects[i];
        let hit = r.intersect(clip);
        if hit.w <= 0. || hit.h <= 0. {
            continue;
        }
        let selected = matches!(&picked, Some(Pick::Node(id)) if id == &n.id);
        let color = hue(n.color.as_deref(), p.text_muted);
        frame.rect_clipped(r, radius, color.alpha(0.09), clip);
        frame.stroke_rounded(
            r,
            radius,
            StrokeStyle::new(if selected { 2.5 } else { 1. }),
            if selected {
                p.accent
            } else {
                color.alpha(0.55)
            },
            clip,
        );
        let Content::Group(title) = &n.content else {
            continue;
        };
        label(
            frame,
            Rect::new(r.x + pad, r.y, r.w - pad * 2., content_height),
            hit,
            card_font.bold(),
            title,
            color,
        );
        hits.push((r, n.id.clone()));
    }
    for edge in &canvas.edges {
        let line = curve(rects[edge.nodes[0]], rects[edge.nodes[1]], edge.sides);
        let visible = line.windows(2).any(|pair| {
            let [a, b] = [pair[0], pair[1]];
            Rect::new(
                a.0.min(b.0) - 6.,
                a.1.min(b.1) - 6.,
                (a.0 - b.0).abs() + 12.,
                (a.1 - b.1).abs() + 12.,
            )
            .intersect(clip)
            .w > 0.
                && a.1.min(b.1) - 6. < clip.bottom()
                && a.1.max(b.1) + 6. > clip.y
        });
        if !visible {
            continue;
        }
        let selected = matches!(&picked, Some(Pick::Edge(id)) if id == &edge.id);
        let color = if selected {
            p.accent
        } else {
            hue(edge.color.as_deref(), p.text_muted)
        };
        let width = if selected {
            3.0
        } else {
            (2.0 * zoom).clamp(1., 3.)
        };
        let strokes: Vec<_> = line
            .windows(2)
            .map(|p| Stroke::Line(p[0].0, p[0].1, p[1].0, p[1].1))
            .collect();
        frame.stroke(&strokes, width, color, clip);
        let size = (12.0 * zoom).clamp(5., 20.);
        if edge.arrows[0] {
            arrow(frame, line[0], line[1], size, color, clip);
        }
        if edge.arrows[1] {
            arrow(frame, line[24], line[23], size, color, clip);
        }
        if !edge.label.is_empty() && zoom >= 0.17 && clip.contains(line[12].0, line[12].1) {
            let w = frame.measure(card_font, &edge.label).min(240.);
            let r = Rect::new(
                line[12].0 - w / 2. - 4.,
                line[12].1 - content_height / 2.,
                w + 8.,
                content_height,
            );
            frame.rect_clipped(r, 4., p.editor_bg, clip);
            label(frame, r.inset(4., 0.), clip, card_font, &edge.label, color);
        }
        edge_hits.push((line.to_vec(), edge.id.clone()));
    }
    for i in order {
        let n = &canvas.nodes[i];
        if matches!(n.content, Content::Group(_)) {
            continue;
        }
        let r = rects[i];
        let hit = r.intersect(clip);
        if hit.w <= 0. || hit.h <= 0. {
            continue;
        }
        let selected = matches!(&picked, Some(Pick::Node(id)) if id == &n.id);
        let color = if selected || link_from.as_ref() == Some(&n.id) {
            p.accent
        } else {
            hue(n.color.as_deref(), p.border)
        };
        frame.rect_clipped(r, radius, p.popup_bg, clip);
        frame.stroke_rounded(
            r,
            radius,
            StrokeStyle::new(if selected { 2.5 } else { 1. }),
            color,
            clip,
        );
        let inner = r.inset(pad, pad);
        let cclip = inner.intersect(clip);
        if focused && inline_id.as_ref() == Some(&n.id) {
            draw_inline(app, frame, inner, cclip);
        } else if zoom >= 0.16 && cclip.w > 4. && cclip.h > 4. {
            let title = Rect::new(inner.x, inner.y, inner.w, content_height);
            match &n.content {
                Content::Text(text) => {
                    // Tiny cards stay inexpensive even on a board with many nodes.
                    let view = &mut app.preview.canvas;
                    let md = view
                        .text
                        .entry(n.id.clone())
                        .or_insert_with(|| markdown_card(text));
                    visible_prose.insert(n.id.as_str());
                    prose(
                        frame,
                        &palette,
                        md,
                        inner,
                        cclip,
                        zoom,
                        &n.id,
                        &mut view.prose,
                        &mut view.scroll,
                    );
                }
                Content::File(file, subpath) => {
                    let display = file.rsplit('/').next().unwrap_or(file);
                    label(frame, title, cclip, card_font.bold(), display, p.text);
                    let key = asset_key(file, subpath.as_deref());
                    app.load_canvas_asset(&key);
                    let body = Rect::new(
                        inner.x,
                        title.bottom(),
                        inner.w,
                        (inner.bottom() - title.bottom()).max(0.),
                    );
                    let view = &mut app.preview.canvas;
                    match view.assets.get(&key) {
                        Some(Some(asset)) => match &asset.material {
                            Material::Note(md) => {
                                visible_prose.insert(n.id.as_str());
                                prose(
                                    frame,
                                    &palette,
                                    md,
                                    body,
                                    cclip,
                                    zoom,
                                    &n.id,
                                    &mut view.prose,
                                    &mut view.scroll,
                                );
                            }
                            Material::Image(pixels)
                                if body.h > 0. && pixels.width > 0 && pixels.height > 0 =>
                            {
                                let scale = (body.w / pixels.width as f32)
                                    .min(body.h / pixels.height as f32);
                                let (w, h) =
                                    (pixels.width as f32 * scale, pixels.height as f32 * scale);
                                frame.pixels_scaled(
                                    Rect::new(
                                        body.x + (body.w - w) / 2.,
                                        body.y + (body.h - h) / 2.,
                                        w,
                                        h,
                                    ),
                                    pixels.width,
                                    pixels.height,
                                    &pixels.rgba,
                                    cclip,
                                );
                            }
                            _ => {}
                        },
                        Some(None) => label(
                            frame,
                            Rect::new(body.x, body.y, body.w, content_height),
                            cclip,
                            card_font,
                            t!("canvas-file-unavailable"),
                            p.text_muted,
                        ),
                        None => {}
                    }
                }
                Content::Link(url) => label(frame, title, cclip, card_font, url, p.accent),
                Content::Other(ty) => label(frame, title, cclip, card_font, ty, p.text_muted),
                Content::Group(_) => {}
            }
        }
        hits.push((r, n.id.clone()));
    }
    if let Some(wire) = &wire {
        let rect = |id: &str| {
            canvas
                .nodes
                .iter()
                .position(|n| n.id == id)
                .map(|i| rects[i])
        };
        if let Some(from) = rect(&wire.id) {
            let end = wire
                .target
                .as_ref()
                .and_then(|(id, side)| rect(id).map(|r| anchor(r, *side)))
                .unwrap_or((wire.at, (0., 0.)));
            let points = bezier(anchor(from, wire.side), end);
            let strokes: Vec<_> = points
                .windows(2)
                .map(|p| Stroke::Line(p[0].0, p[0].1, p[1].0, p[1].1))
                .collect();
            frame.stroke(&strokes, 2., p.accent, clip);
        }
    }
    let text = if link_from.is_some() {
        t!("canvas-connect-hint")
    } else {
        ""
    };
    let view = &mut app.preview.canvas;
    view.cards = hits;
    view.edges = edge_hits;
    view.prose
        .retain(|id, _| visible_prose.contains(id.as_str()));

    if !read_only
        && app.cursor_inside()
        && let Some((rect, id, side)) = app.json_canvas_edge_hover_at(app.mouse_position())
    {
        let target = wire
            .as_ref()
            .and_then(|w| w.target.as_ref())
            .is_some_and(|(target, edge)| target == id && *edge == side);
        draw_port(frame, rect, side, clip, p, target);
    }
    let view = &mut app.preview.canvas;
    if canvas.nodes.is_empty() {
        label(
            frame,
            clip.inset(20., 20.),
            clip,
            font,
            t!("canvas-empty"),
            p.text_muted,
        );
    }
    frame.rect_clipped(
        Rect::new(area.x, area.y, area.w, tool_height),
        0.,
        p.popup_bg,
        area,
    );
    for (name, action, rect) in tools {
        let enabled = match action {
            Action::Fit | Action::ZoomIn | Action::ZoomOut => true,
            Action::Add(_) => !read_only,
            Action::Edit | Action::Link => !read_only && matches!(picked, Some(Pick::Node(_))),
            Action::Open => matches!(picked, Some(Pick::Node(_))),
            Action::Delete => !read_only && picked.is_some(),
        };
        frame.rect_clipped(
            rect,
            5.,
            p.text.alpha(if enabled { 0.08 } else { 0.03 }),
            area,
        );
        label(
            frame,
            rect.inset(7., 0.),
            area,
            font,
            name,
            if enabled { p.text } else { p.text_dim },
        );
        if enabled {
            view.buttons.push((rect.intersect(area), action));
        }
    }
    if !text.is_empty() {
        label(
            frame,
            Rect::new(area.x + 10., area.bottom() - 31., area.w - 20., 26.),
            area,
            font,
            text,
            p.accent,
        );
    }
}

fn toolbar(
    frame: &mut Frame<'_>,
    area: Rect,
    font: Font,
) -> (Vec<(&'static str, Action, Rect)>, f32) {
    let (mut x, mut y) = (area.x + 6., area.y + 6.);
    let tools = [
        (t!("canvas-fit"), Action::Fit),
        ("+", Action::ZoomIn),
        ("−", Action::ZoomOut),
        (t!("canvas-add-text"), Action::Add(NewCard::Text)),
        (t!("canvas-add-file"), Action::Add(NewCard::File)),
        (t!("canvas-add-link"), Action::Add(NewCard::Link)),
        (t!("canvas-add-group"), Action::Add(NewCard::Group)),
        (t!("canvas-edit"), Action::Edit),
        (t!("canvas-connect"), Action::Link),
        (t!("canvas-open"), Action::Open),
        (t!("canvas-delete"), Action::Delete),
    ]
    .into_iter()
    .map(|(name, action)| {
        let w = (frame.measure(font, name) + 14.)
            .max(24.)
            .min((area.w - 12.).max(1.));
        if x > area.x + 6. && x + w > area.right() - 6. {
            x = area.x + 6.;
            y += 32.;
        }
        let rect = Rect::new(x, y, w, 28.);
        x += w + 4.;
        (name, action, rect)
    })
    .collect();
    (tools, y - area.y + 34.)
}

fn draw_port(frame: &mut Frame<'_>, card: Rect, side: Side, clip: Rect, p: &Palette, target: bool) {
    let ((x, y), _) = anchor(card, side);
    let size = if target { 6. } else { 3.5 };
    let rect = Rect::new(x - size, y - size, 2. * size, 2. * size);
    frame.rect_clipped(
        rect,
        size,
        if target { p.accent } else { p.text_muted },
        clip,
    );
}

fn draw_inline(app: &mut App, frame: &mut Frame<'_>, area: Rect, clip: Rect) {
    let Some(mut inline) = app.preview.canvas.inline.take() else {
        return;
    };
    inline.hit = clip;
    if clip.w > 1. && clip.h > 1. {
        let wrap = crate::view::fields::wrap_ui_area(app, frame, area.w, &mut inline.field, true);
        let caret = frame.within(clip, |frame| {
            crate::view::fields::draw_ui_area(app, frame, area, &mut inline.field, wrap, "", true)
        });
        if let Some((x, y)) = inline.initial_click.take() {
            let pos = inline.field.view.position_at_point(x, y);
            inline.field.set_caret(pos, false);
            app.request_redraw();
        }
        app.ime.cursor = caret.filter(|r| clip.contains(r.x, r.y));
    }
    app.preview.canvas.inline = Some(inline);
}

#[allow(clippy::too_many_arguments)]
fn prose(
    frame: &mut Frame<'_>,
    palette: &Arc<Palette>,
    md: &winc_preview::markdown::Markdown,
    area: Rect,
    clip: Rect,
    zoom: f32,
    id: &str,
    layouts: &mut HashMap<String, ProseLayout>,
    scrolls: &mut HashMap<String, CardScroll>,
) {
    let body = area.intersect(clip);
    if body.w <= 0. || body.h <= 0. || area.w < 4. {
        return;
    }
    let key = (area.w, area.h, zoom);
    let mut temporary = None;
    if !layouts
        .get(id)
        .is_some_and(|old| old.key == key && Arc::ptr_eq(palette, &old.palette))
    {
        let layout = layout_prose(frame, palette, md, key);
        if layouts.len() < 32 || layouts.contains_key(id) {
            layouts.insert(id.to_owned(), layout);
        } else {
            temporary = Some(layout);
        }
    }
    let layout = temporary.as_ref().unwrap_or_else(|| &layouts[id]);
    let limit = (layout.height - area.h).max(0.) / zoom;
    let mut offset = 0.;
    if limit > 0. {
        let scroll = scrolls.entry(id.to_owned()).or_default();
        scroll.limit = limit;
        scroll.offset = scroll.offset.min(limit);
        scroll.hit = body;
        offset = scroll.offset * zoom;
    } else {
        scrolls.remove(id);
    }
    draw_typeset_items(
        frame,
        &layout.items,
        (area.x, area.y - offset),
        palette.popup_bg,
        body,
    );
    if limit > 0. {
        let height = (area.h * area.h / layout.height).max(10.).min(area.h);
        let top = (area.h - height) * (offset / (layout.height - area.h));
        frame.rect_clipped(
            Rect::new(area.right() - 2., area.y + top, 2., height),
            1.,
            palette.text_muted.alpha(0.55),
            clip,
        );
    }
}

fn layout_prose(
    frame: &mut Frame<'_>,
    p: &Arc<Palette>,
    md: &winc_preview::markdown::Markdown,
    (width, height, zoom): (f32, f32, f32),
) -> ProseLayout {
    let mut memo = Memo::default();
    let token = |kind| p.token(kind);
    let mut cx = Cx {
        frame,
        base: (16.0 * zoom).clamp(5., 64.),
        prose: PROSE_FONT,
        token: &token,
        surface: p.popup_bg,
        accent: p.accent,
        colors: Colors::new(p.text, p.text_muted, p.accent, p.dark),
        dark: p.dark,
        images: &HashMap::new(),
        image_path: &|_| None,
        wanted: Vec::new(),
        memo: &mut memo,
        toggled: &HashSet::new(),
        text: String::new(),
        chars: 0,
        raw: None,
        cell: None,
        preedit: false,
        line_numbers: false,
        code_wrap: true,
        tall: height,
        repeat: 0,
        toggles: HashMap::new(),
        bleed: (0., 0.),
        heading_number: None,
    };
    let env = Env {
        color: p.text,
        italic: false,
        depth: 0,
    };
    let mut y = 0.0;
    let mut out = Out::default();
    let mut height_used = 0.;
    for block in &md.blocks {
        let (before, after) = winc_typeset::margins(block, cx.base, false);
        y += before;
        height_used = y + cx.block(block, 0., y, width, env, &mut out).height;
        y = height_used + after;
    }
    ProseLayout {
        key: (width, height, zoom),
        palette: Arc::clone(p),
        height: height_used,
        items: out.items,
    }
}
