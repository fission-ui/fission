# Projects

Create a project called *Station library*. Close the window and run the same
command again. The row is still there, with the same project number.

```sh
cargo run -p store-sqlite
cargo test -p store-sqlite
```

[The view](src/app.rs) shows the recent projects. It doesn't open the
database. [The reducers](src/state.rs) ask the host to run a migration, read
the rows and write each project. A successful write and a successful refresh
are two different things: retrying a failed read shouldn't create a second
project.

Look at [the transaction](src/transaction.rs). Both the project and its
audit entry must be written, or neither should exist. The tests reopen a
database and exercise a failed audit insert to check both cases.

On the website, Projects uses SQLite in the browser, not the database on
your desktop. You'll need a secure, cross-origin isolated page with the
SQLite assets. See the [storage guide](https://fission.rs/docs/guides/storage-and-sqlite/).

If you copy this app out of the workspace, take [the fonts and their licence](../../assets/fonts/DejaVuSerif/)
with it. [The typeface module](../../assets/fonts/DejaVuSerif/mod.rs) uses `include_bytes!` to embed the typefaces.
