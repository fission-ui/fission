# Counter

Run `cargo run -p counter` and press **Increment** a few times. Resize the window.
The number stays put. Where does Fission keep it if each call to the view creates
a new `Text`?

Look at [the component](src/lib.rs). The `state` block gives this instance of
`CounterApp` its own count. The button's inline reducer changes that count and
Fission builds the next view from it. That's all the state this app needs.

[The desktop entry point](src/main.rs) starts the app. The website mounts the
same component. [The test](tests/counter.rs) clicks the button before and after
resizing. Run it with `cargo test -p counter`.

Next, try [My tasks](../todo-design-system/). Each task has its own identity,
and more than one component needs to know which tasks you've finished.
