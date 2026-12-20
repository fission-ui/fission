# Maintaining the platform and renderer forks

The branch in each manifest tells Cargo **where to look for updates**.
`Cargo.lock` records **what we built**. A submodule update alone does not
change the code linked into a Fission application.

| Dependency | Upstream line | Fission source | What Cargo builds |
| --- | --- | --- | --- |
| Vello | [main](https://github.com/linebender/vello/tree/main) | [fission-integration-0.5](https://github.com/fission-ui/vello/tree/fission-integration-0.5) | Five Git packages from the same commit as the Vello submodule. |
| Winit | [v0.30.x](https://github.com/rust-windowing/winit/tree/v0.30.x) | [fission-integration](https://github.com/fission-ui/winit/tree/fission-integration) | One Git revision of `fission-winit` across the desktop and mobile shells. There is no Winit submodule. |
| Android Activity | [main](https://github.com/rust-mobile/android-activity/tree/main) | [worka](https://github.com/fission-ui/android-activity/tree/worka) | Winit's crates.io dependency. The submodule records the corresponding source, not a local override. |

For an existing checkout, refresh the submodule URLs before checking out the
recorded revisions:

```sh
git submodule sync --recursive
git submodule update --init --recursive
```

## Updating a fork

1. Compare the integration branch with its upstream line. Check which fork
   fixes upstream now implements. Merge on the integration branch, keeping
   both histories and testing any conflict resolutions. A new Winit major
   version needs a shell migration, not a merge into the 0.30 line.
2. Push the tested fork commit first. Update the affected lock entries with
   `cargo update -p` and review the resulting diff. For Vello, update the
   gitlink as well; see [the renderer notes](vello/FISSION.md). For Android
   Activity, match the registry release to its source and check both the
   NativeActivity and GameActivity startup paths.
3. Run `scripts/check_vello_fork.sh` after committing the gitlink, then
   `scripts/check_published_dependency_boundaries.sh`. Confirm a locked
   build resolves the intended sources. Do not copy packages into the tree
   or add local path overrides to make a checkout pass.
