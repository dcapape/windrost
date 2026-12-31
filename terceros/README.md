# Our changes to the programs of others

A folder for each program that windrost carries with changes and that has no copy on GitHub with them.
`cargo xtask components prepare` downloads the code that its author publishes on crates.io, checks it,
applies the changes and builds it in `target/`.

| Folder | Program | License |
|---|---|---|
| `brush-shell/` | [brush](https://github.com/reubeno/brush), which in windrost is `bash` and `sh` | MIT |
| `grit-git/` | [Grit](https://github.com/gitbutlerapp/grit), which in windrost is `git` | GPL-2.0-only |

`grit-git/` is under its own license, GPL version 2 only, and so are its changes. It is a program apart:
do not put code of windrost in it, nor any of its code in windrost.

In each folder:

- `SHA256SUMS`: the files that are downloaded, with their version.
- `<library>.patch`: the changes to each one, if there are any.
- `Cargo.toml` and `Cargo.lock`: what joins them, and the exact versions of the rest.
- `LICENSE`: the one that goes in windrost with the program.

## Changing something

1. Run `cargo xtask components prepare`, which leaves the code in `target/<name>-<version>/source`.
2. Copy that folder, change the copy and try it with `cargo build --release --target
   x86_64-pc-windows-gnu`.
3. Make the patch again, from the code of its author to yours: `diff -urN a/<library>-<version>
   b/<library>-<version>`, with the paths starting in `a/` and `b/` followed by `src/`.
4. Raise the last number of its version in `components.txt` (`-mios.2`): that is how `prepare` knows
   that it has to build it again. Then run `cargo xtask components`.

For a new version of its author, change also the versions in `SHA256SUMS`, `Cargo.toml` and
`components.txt`.
