# Rules for working on windrost

## Registry: test only inside windrost

Do not test the registry on the user's Windows, not even with temporary keys in
`HKCU`. That includes the APIs (`Reg*`, `Nt*Key`), `reg.exe`, `regedit`, scripts and our
own programs. Everything is tested inside windrost, in a virtual machine.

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
- What only makes sense in windrost stays in the `mi-os` branch. Anything useful to everyone also goes to
  the original, in a branch of its own from `upstream/main`, with a pull request in English. New
  texts there are in Turkish, with their English.
- Say in each pull request what has not been tested on a real Windows.

Pull requests in `Alttrest/RustShell`. #1, #3, #5, #9 and #10 were merged on 29-12-2026. These are
open, rebased on 30-12-2026 except #6, which waits for the author's decision:

| PR | Branch of the fork | What |
| --- | --- | --- |
| [#2](https://github.com/Alttrest/RustShell/pull/2) | `pr/languages` | A file for each language, and Spanish |
| [#4](https://github.com/Alttrest/RustShell/pull/4) | `pr/highlight-pointer` | Highlight what is under the pointer |
| [#6](https://github.com/Alttrest/RustShell/pull/6) | `pr/weather-city` | Weather only for a chosen city |
| [#7](https://github.com/Alttrest/RustShell/pull/7) | `pr/desktop-file-actions` | File actions for the desktop icons |
| [#8](https://github.com/Alttrest/RustShell/pull/8) | `pr/taskbar-options` | Taskbar options |
| [#11](https://github.com/Alttrest/RustShell/pull/11) | `pr/notification-area` | Notification area without Explorer, on top of #8 |
| [#12](https://github.com/Alttrest/RustShell/pull/12) | `pr/clock-settings` | Regional formats, seconds and hiding the clock |
| [#13](https://github.com/Alttrest/RustShell/pull/13) | `pr/start-menu-icons` | Repaint Start when an icon arrives |

The author wants #8 first and then #11. After merging one, these need a rebase: #2 with #6, #7, #8
and #11; #4 with #8 and #11; #12 with #6, #8 and #11; #7 with #11. #13 conflicts with none.

Their screenshots are in the branch `pr-images` of the fork, and the descriptions link to its commits:
do not delete it.
