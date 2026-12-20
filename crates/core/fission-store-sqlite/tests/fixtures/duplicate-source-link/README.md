# Duplicate Fission source link regression

This Wasm `cdylib` deliberately links the current path source of
`fission-store-sqlite` with the pre-fix Fission revision `c7075c0e`. Both
providers call the SQLite bridge, so both implementations must be retained in
the final module. Before the dynamic bridge lookup fix, wasm-bindgen generated
duplicate descriptor symbols for the two static JavaScript imports.

This fixture is its own Cargo workspace. Its `Cargo.lock` must resolve the same
`wasm-bindgen` version as the repository lock and the installed CLI. Otherwise
linking succeeds but the CLI cannot read the Wasm descriptors.

From the Fission workspace root, check `wasm-bindgen --version` and run:

```sh
scripts/test_store_sqlite_duplicate_wasm_sources.sh
```

When updating the workspace bindings, refresh the coupled crates together:

```sh
cargo update --manifest-path crates/core/fission-store-sqlite/tests/fixtures/duplicate-source-link/Cargo.toml \
  -p wasm-bindgen -p wasm-bindgen-futures -p js-sys -p web-sys
```

Compare the two locked `wasm-bindgen` versions before committing. Keep the
historical Fission revision unchanged and rerun the script. Its final Node
check must observe both providers calling the packaged bridge.
