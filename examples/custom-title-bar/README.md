# Scratchpad

```sh
cargo run -p custom-title-bar
cargo test -p custom-title-bar
```

Edit the title and write a few lines. The word count follows the text.
Drag the dark strip to move the window, then try the same gesture over
the note. One moves the window; the other selects text.

Now close the window. If you haven't changed anything it closes straight
away. If you have, choose **Keep editing**. Your note is still there.
Close it again and choose **Discard changes**. The note lives in this
window only, so once you discard it there's nothing to reopen.

[The desktop entry point](src/main.rs) turns off native decorations.
[The app](src/app.rs) gives the title bar a `WindowDragRegion`.
[The three controls](src/window_buttons.rs) request changes through
`WINDOW_CONTROL`; they don't pretend the window was maximised if the host
rejected the request. The [website preview](../../website/showcase/) reuses the
note editor and leaves out controls that can't move or close a browser tab.

There's a difference between the Close button we drew and a close request
from the operating system. The former calls our reducer directly. The latter
arrives via `on_window_close_requested`. [The reducer](src/state.rs) keeps
the request ID while you're deciding and answers that same request. In a
document editor you'd wait for a successful save before accepting. A failed
save should leave the document open.

The automated tests cover editing, word count, embedded layout and both
close paths. On Linux, run the two native close checks in their own display:

```sh
xvfb-run -a cargo test --locked -p custom-title-bar --test live_e2e -- --ignored --test-threads=1
```

Drag, minimise, maximise and restore still need a native window manager.
See [the desktop test procedure](../../docs/testing/custom-title-bar.md).

The heading and the note use [DejaVu Serif](../../assets/fonts/DejaVuSerif/).
Both hosts register those files, so the editable text doesn't depend on a
system font. Keep the licence with the files if you copy this example.
