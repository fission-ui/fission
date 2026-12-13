# Pipeline

Drag **Transform** away from the other two nodes and watch what happens to
both connections. Grab its corner to resize it. Switch to **Preview**, pan
across the graph and go back to **Edit**. You still have the same three nodes,
in the positions you left them. **Reset** puts them back.

```sh
cargo run -p interactive-canvas-example
cargo test -p interactive-canvas-example
```

The [editor](src/canvas_panel.rs) uses `InfiniteCanvas` to select, move and
resize nodes. In [Preview](src/viewer_panel.rs) all you want is to explore
a diagram, so an `InteractiveViewer` owns the pan and zoom gestures.

Both views use [the same state](src/state.rs). Try narrowing the window
after a drag. The nodes stack vertically on a phone, but each still has its
own ID and keeps its edits. The [pointer test](tests/pipeline.rs) exercises
the difference between dragging a node and moving the camera.

To run the Web target from the repository root:

```sh
fission run --target web --project-dir examples/interactive-canvas
```
