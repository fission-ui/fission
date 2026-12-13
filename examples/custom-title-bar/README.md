# Scratchpad

```sh
cargo run -p custom-title-bar
cargo test -p custom-title-bar
```

Edit the title and write a few lines. The word count follows the text.
Drag the dark strip to move the window, then try the same gesture over
the note. One moves the window; the other selects text. This is a scratchpad:
closing the window discards the note.

[The desktop entry point](src/main.rs) turns off native decorations.
[The app](src/app.rs) gives the title bar a `WindowDragRegion`.
[The three controls](src/window_buttons.rs) request changes through
`WINDOW_CONTROL`; they don't pretend the window was maximised if the host
rejected the request. The [website preview](../../docs2/showcase/) reuses the
note editor and leaves out controls that can't move or close a browser tab.

The automated tests cover editing, word count and embedded layout. Drag,
minimise, maximise, restore and close still need a native window manager.
See [the desktop test procedure](../../docs/testing/custom-title-bar.md).

The heading and the note use [DejaVu Serif](../../assets/fonts/DejaVuSerif/).
Both hosts register those files, so the editable text doesn't depend on a
system font. Keep the licence with the files if you copy this example.
