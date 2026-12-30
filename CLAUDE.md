# Rules for working on mi-os

## Registry: test only inside mi-os

Do not test the registry on the user's Windows, not even with temporary keys in
`HKCU`. That includes the APIs (`Reg*`, `Nt*Key`), `reg.exe`, `regedit`, scripts and our
own programs. Everything is tested inside mi-os, in a virtual machine.

On 27-12-2026, a test that created and renamed keys in `HKCU` coincided with a blue
screen: `CmpKeySecurityIncrementReferenceCount`, from the Windows registry code, failed.

- To find out how Windows responds, use Microsoft's documentation. If that is not enough, ask the
  user.
- `cargo xtask test compare` runs the programs in `COMPARED` on Windows
  (`xtask/src/main.rs`), and `cargo xtask test`, with no names, includes it. There must be
  none there that uses the registry. On branches where `registro.exe` is still present, run neither
  of the two.

## After merging a branch: leave nothing behind

A merge into `main` is finished once its branch, here and on GitHub, and its worktree are gone.
Whoever merges cleans up, right after pushing `main`. Leave the branch and its worktree alone if
someone is still working there, even if everything in it is merged: another session, or changes
that are not committed.

1. Check that nothing is lost:
   - `git fetch --prune`, and then `git merge-base --is-ancestor <branch> origin/main` must succeed. Do
     the same with `origin/<branch>` if it exists.
   - `git -C <worktree> status --porcelain` must print nothing.
   - git ignores `target/`, `third_party/` and `vm/`: it says nothing about them, and deletes them too.
     Look for clones with commits or changes that are nowhere else, links to other folders, and ISOs
     that the user still needs. If something cannot be generated again, ask the user.
2. Remove what the worktree has in VirtualBox: its machine, `mi-os-<folder>`, if it exists, and the disks
   and ISOs registered from its folder. If a machine is on, someone is using it: stop here. Never
   touch the machine `mi-os`, which is the user's. If the disk of `mi-os-<folder>` has files of the user,
   ask first.
3. From the main folder, in this order, because git does not delete a branch that a worktree has open:

   ```
   git worktree remove <worktree>
   git branch -d <branch>
   git push origin --delete <branch>
   git fetch --prune
   git worktree prune
   ```

   The third one only if the branch is on GitHub. Do not use `--force` or `-D`: if git refuses, find out
   why. If a program has files open and part of the folder stays, say so instead of closing it.
4. Check with `git worktree list`, `git branch -a` and the folder `.claude/worktrees` that only `main`
   and the branches in progress are left. Tell the user what was deleted.

The branches of our forks that have an open pull request stay until it is closed.

## RustShell: the fork and the pull requests

The desktop is [RustShell](https://github.com/Alttrest/RustShell), from our fork
`dcapape/RustShell`, branch `mi-os`. `components.txt` pins its commit: after changing the fork, push
it, update the pin and run `cargo xtask components prepare`.

- Do not run RustShell on the user's Windows: it takes over the taskbar.
- What only makes sense in mi-os stays in the `mi-os` branch. Anything useful to everyone also goes to
  the original, in a branch of its own from `upstream/main`, with a pull request in English. New
  texts there are in Turkish, with their English.
- Say in each pull request what has not been tested on a real Windows.

Pull requests opened on 28-12-2026, and #12 on 29-12-2026, in `Alttrest/RustShell`:

| PR | Branch of the fork | What |
| --- | --- | --- |
| [#1](https://github.com/Alttrest/RustShell/pull/1) | `pr/gnu-build` | Build without `rc.exe` |
| [#2](https://github.com/Alttrest/RustShell/pull/2) | `pr/languages` | A file for each language, and Spanish |
| [#3](https://github.com/Alttrest/RustShell/pull/3) | `pr/active-window` | The active window in the taskbar |
| [#4](https://github.com/Alttrest/RustShell/pull/4) | `pr/highlight-pointer` | Highlight what is under the pointer |
| [#5](https://github.com/Alttrest/RustShell/pull/5) | `pr/start-menu` | Empty search and current apps in Start |
| [#6](https://github.com/Alttrest/RustShell/pull/6) | `pr/weather-city` | Weather only for a chosen city |
| [#7](https://github.com/Alttrest/RustShell/pull/7) | `pr/desktop-file-actions` | File actions for the desktop icons |
| [#8](https://github.com/Alttrest/RustShell/pull/8) | `pr/taskbar-options` | Taskbar options |
| [#9](https://github.com/Alttrest/RustShell/pull/9) | `pr/desktop-refresh` | Follow the changes other programs make to the desktop |
| [#10](https://github.com/Alttrest/RustShell/pull/10) | `pr/recycle-bin` | The Recycle Bin on the desktop, on top of #9 |
| [#11](https://github.com/Alttrest/RustShell/pull/11) | `pr/notification-area` | Notification area without Explorer, on top of #8 |
| [#12](https://github.com/Alttrest/RustShell/pull/12) | `pr/clock-settings` | Regional formats, seconds and hiding the clock |

#3 and #4 conflict a little: whichever is merged second needs a rebase. So does #12 with #3, #6, #8 and
#11. If both #7 and #10 are merged, the file actions of #7 have to leave the Recycle Bin
out, as in our branch.
