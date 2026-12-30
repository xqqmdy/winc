# Maki Catppuccin Mocha for Markdown

This fork supports standalone JSON themes for Winc's native editable Markdown view. The [Maki Catppuccin Mocha example](examples/markdown-themes/maki-mocha.json) ports colors from the Obsidian theme. The feature is off by default.

## Enable a theme

Install the fork with `cargo install --path crates/winc --locked --force`, then run `~/.cargo/bin/winc` instead of the system binary. Copy the example JSON to `~/.config/winc/markdown-themes/maki-mocha.json` and merge this into the existing `markdown` section of `~/.config/winc/config.json`:

```json
{
  "markdown": {
    "theme": "maki-mocha"
  }
}
```

Use a dark Winc theme and open an editable Markdown file in Preview mode. Source, Split, read-only and light views retain their original styling. Remove `markdown.theme` to restore the stock palette. The earlier `markdown.makiMocha` switch is no longer used.

## Customize a theme

Put a separate JSON file in the `markdown-themes` subdirectory next to `config.json`. Set `markdown.theme` to its filename without `.json`. Theme names accept letters, digits, underscores and hyphens.

The example lists all color keys. Use hex colors in `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA` form, and optionally set `quoteItalic`. Unspecified fields inherit Winc's stock styles. An invalid or unreadable file shows a warning and falls back to the stock palette. Changes are checked on the next redraw of an eligible Markdown view, at most once per second. Switching files or scrolling will trigger a redraw.

Winc still controls layout, editing behavior and font metrics. Obsidian-specific tag styling, callout variants, and link-hover styles are not ported. Broken links still use Winc's error underline.

## Sample

# **Cyan heading**

Body text, **bold text**, *italic text*, `inline code`, ~~struck text~~ and ==highlighted text==.

> A yellow italic quote.

* Unordered item
* [x] Completed
* [ ] Open

1. Numbered item

[[Local note]] and [external link](https://winc.si).

| Item | State |
| :--- | :--- |
| Markdown | Editable |

```rust
// Example
fn main() {
    let count = 3;
    println!("Count: {count}");
}
```

## Follow-up

* [ ] Compare against the source theme in a live visual review on Niri.
* [ ] Recheck editable view behavior when updating the upstream baseline.
