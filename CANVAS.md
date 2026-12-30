# JSON Canvas in Winc

Open an Obsidian `.canvas` file in Winc. It defaults to the Canvas view; switch to Source or Split from the tab's preview controls. Use the toolbar to fit the board, zoom, or add text, file, web and group cards.

* Drag the empty background or use the middle mouse button to pan. Scroll to pan; hold Ctrl or Command while scrolling to zoom at the pointer. When a text or Markdown file card overflows, scroll over its body to read more without moving the board. Once the card reaches the end, further scrolling pans the board.
* Drag inside a card to move it. Drag any edge or corner to resize it; the cursor shows the resize direction. Hover over a card edge to reveal only that edge’s midpoint connection handle. It hides when the pointer moves to the card body or away, even when the card is selected.
* Double-click a text card, or select it and choose Edit, to edit Markdown source inside the card. Enter inserts a line break. Click outside the field or press Ctrl+Enter (Command+Enter on macOS) to apply the edit and return to rendered Markdown. Escape discards the current draft. Other card types still use the toolbar prompt.
* Drag from an edge midpoint to an edge of another card. The preview snaps to the midpoint of the target edge. Release on empty space or press Escape to cancel. The toolbar Connect action is also available. Select the curve itself to delete the connection. Deleting a card also removes its connections.
* File cards resolve paths from the Obsidian vault when available. Without `.obsidian`, Winc uses the Canvas folder and its ancestors within the open workspace or repository. If a file has moved, Winc tries matching path suffixes at those locations before a bounded search. Open the folder containing both the Canvas and the attachments as a workspace if neither is in a repository. Missing files and references outside the allowed root are not loaded. File cards can show Markdown excerpts and local images. Web cards show only URLs and open in the default browser on request.
* Changes use normal Winc undo and redo. Use Save to persist the edited Canvas. Winc preserves additional JSON fields and writes normalized JSON formatting.

## Install

From the repository root:

```sh
cargo install --path crates/winc --locked --force
```

No installed executable is kept in this repository. Follow the usual Cargo installation path or run `~/.cargo/bin/winc` directly if the distribution version takes precedence.

## Interaction notes

Resize hit zones and connection handles use screen pixels so they remain usable when zooming. Connection handles take priority over resize in their immediate vicinity. The inline field reuses Winc’s multiline text control, including IME, selection, and clipboard handling. Drafts become a single document undo step when applied, and Save applies the draft before writing the file. Rendered text and Markdown file bodies are clipped independently of the board; a thin indicator shows the card scroll position. Scrolling the body does not change the document.

## Scope and follow-up

* [ ] Add multi-card selection and group moves.
* [ ] Add live Markdown styling inside the text editor. Text cards currently render Markdown outside editing mode.
* [ ] Improve large-board performance with persistent card layout and a spatial index.
* [ ] Extend Markdown file-card heading and block matching, and support embedded note images.
* [ ] Add native touch gestures and keyboard controls for manipulating cards.
* [ ] Consider support for remote file previews without fetching web cards.
