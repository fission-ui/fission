# My tasks

Type a task, switch to dark mode and then press **Add**. The colours change
while you're typing, but your text stays put. Now tick the task and clear the
completed ones. The count, the bar and the list all use the same set of tasks.

```sh
cargo run -p todo-design-system
cargo test -p todo-design-system
```

Open [the app](src/widgets/todo_app.rs) first. It composes
[the input](src/widgets/todo_composer.rs), [the list](src/widgets/todo_list.rs)
and [the footer](src/widgets/completed_footer.rs). The
[reducers](src/state.rs) use a task's ID, not its position in that list.
Try adding the same title twice and ticking only the second one.

Where does the green come from? [build.rs](build.rs) generates the design
system from [these tokens](design/tokens.json). [configure_env](src/lib.rs)
selects the light or dark theme. The widgets read the current theme and
[translations](i18n/) from the environment. A task you type is your own text;
only the labels and starter tasks need translating.

The [design package](design/dsp.json) names two [DejaVu Serif faces](../../assets/fonts/DejaVuSerif/).
Fission embeds them at build time. You don't need to install them locally.

These tasks are in memory. For data that survives closing the window, try
[Projects](../store-sqlite/).
