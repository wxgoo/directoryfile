Directory File - source code
============================

A two-pane file manager written in Rust with eframe/egui 0.31.
It is an original program; only its behaviour was studied, not any other
program's code, logos or names.

How to build and run
--------------------
Install Rust (https://rustup.rs), then in this folder:

    cargo build                 # compile
    cargo test                  # 368 unit tests (3 slow/live checks are ignored)
    cargo run -- --screenshot shots/now.png
                                # draw the window once, save it as a PNG, exit

Release packages (v0.1.67)
--------------------------
Windows:   DirectoryFile.exe, FilePilot-exe-win-x64.zip
Linux:     directoryfile_0.1.67_amd64.deb, DirectoryFile-v0.1.67-linux-x86_64.tar.gz,
           DirectoryFile-v0.1.67-linux-aarch64.tar.gz, directoryfile-0.1.67-rpm.spec,
           directoryfile-0.1.67.desktop
macOS:     DirectoryFile-v0.1.67-macos-arm64.dmg / .tar.gz,
           DirectoryFile-v0.1.67-macos-x86_64.dmg / .tar.gz (with DirectoryFile.app)
Source:    DirectoryFile-src-v0.1.67.zip (one cross-platform source tree for all
           architectures; includes the Rust icon and Linux packaging tools)

The app only ever draws a window on request:
  cargo run -- --screenshot shots/chinese.png sample_zh   # show app/sample_zh
  cargo run -- --screenshot shots/english.png --lang en sample_zh

Colour themes
-------------
Five built-in themes: macOS Sequoia light (the default - a clean, bright
light scheme with clear layers), Windows 11 Mica, Bright light (bright teal on
a near-white translucent surface), Modern warm grey and Dark night, plus two
automatic ones: "跟随系统 / Follow the system" takes the light or dark setting
from Windows itself, and "按时间切换 / By time of day" is dark from 19:00 until
07:00. Pick one from View > Theme in the menu bar; the choice is remembered in
APPDATA/DirectoryFile/theme.txt. You can also start with a specific theme for
screenshots:

  DirectoryFile.exe --screenshot shot.png --theme mac [folder]
  --theme mac | win11 | bright | warm | dark | system | time
                                system = follow Windows, time = follow the clock

The navigation buttons are larger, with right-click Back/Forward history and a
Locations menu. The address bar reads
like Windows Explorer: plain text crumbs, one ▾ beside the last folder name;
that menu lists the current folder's subfolders. "Quick access" lives in the
navigation tree above This PC. At start-up it reads the four most recently
visited folders from APPDATA/DirectoryFile/recent_dirs.txt and keeps that list
fixed for the session - no reshuffling while you navigate; the next launch
reads the latest four again. Each entry shows only the folder name, with no
expand arrow, and a click opens it in the file pane without scrolling the tree
to its physical location. Right-click a details column heading for the Sort By
menu.
The folder tree on the left is built like Explorer's: "This PC" is the only
root and it is open at start-up. Inside it come 桌面 (Desktop), 文档
(Documents), 下载 (Downloads) and 图片 (Pictures), then the drives, then the
Recycle Bin and the network. The other shell folders are left out so the
panel stays short. Double-clicking a tree folder reveals the child folders
below it and opens it in the active file pane. Clicking a drive (or its
expand arrow) expands only that drive, folding every other drive and the
folders expanded beneath them - just like Explorer's navigation pane.
Right-click any tree node for Explorer's navigation-pane menu: open, open in a
new tab, expand/collapse, new folder, open terminal (cmd / PowerShell, also as
administrator), add/remove bookmark, remove from Quick access, copy path,
rename, delete, delete permanently, properties, compress to ZIP and show in
the system file manager. Every command carries the folder that was clicked,
not the file pane's selection; virtual roots only get expand/collapse and the
Recycle Bin only gets "open".

Clicking 回收站 / Recycle Bin opens a window with everything in the bins of
every drive: the name, the path the file had, and check boxes. 还原 puts the
files back where they were, 永久删除 removes them from the bin for good, and
清空回收站 empties every bin.

The window opens maximized; $RECYCLE.BIN and "System Volume Information" are
left out of the tree and of the file list.

Self-test switches used while checking the layout (development only):
  FILEPILOT_RENAME_DEMO=1        open the in-place rename field in the list
  FILEPILOT_GRID_RENAME_DEMO=1   the same field in the tile view
  FILEPILOT_COLS_DEMO=1          widen the name column
  FILEPILOT_EXPAND_DEMO=a|b/c    open one or more folders in place, e.g.
                                FILEPILOT_EXPAND_DEMO=项目资料|项目资料/设计
                                (paths are relative to the pane's folder)
  FILEPILOT_MENU_DEMO=1          draw a stand-in view menu made of the same
                                egui selectable_labels, to check that a
                                selected item keeps readable text in every
                                theme (no solid colour blocks)
  FILEPILOT_TOOL_DEMO=viewer     open the resizable F3 preview dock on the
                                first file in the start folder (used for the
                                preview-*.png self-checks)
  FILEPILOT_EXTRACT_DEMO=1       build a sample archive next to the start
                                folder and unpack it, so the screenshot shows
                                the built-in extraction working
  FILEPILOT_EXTRACT_MENU_DEMO=1  draw the archive commands of the right-click
                                menu as a stand-in, to check their layout
  FILEPILOT_DIALOG_DEMO=1        open the Properties dialog at start-up, so a
                                screenshot can check its close button

Folders in the file list have a `>` / `v` arrow. Clicking it - or pressing
Right on a folder - reveals that folder's children as indented rows in the
same list; pressing Left on an open folder folds them again. Each pane keeps
its own expansion state; the sidebar tree is unaffected.

What is in here
---------------
  src/main.rs      start-up, command line, the --screenshot self-test
  src/app.rs       the window: menus, toolbar, panes, actions
  src/panel.rs     a pane, its tabs, the folder tree, selection
  src/model.rs     reading folders, sorting, formatting, thumbnails
  src/ops.rs       copy, move, rename, delete, new folder, zip
  src/ui.rs        everything that is drawn: path row, lists, icon views,
                   the in-place rename field, the folder tree
  src/preview.rs   F3 built-in preview: text/book/image/media loaders, the
                   SWF header reader and the audio/video players
  src/explorer_cleanup.rs
                   removing the per-user shell keys left behind by the
                   retired "default file manager" feature
  src/readme.rs    the manual shown by F1 / Help > About, in Chinese and
                   in English
  src/columns.rs   the four details columns and their dragged widths
  src/drives.rs    the machine's drives and their free space
  src/icons.rs     the small drawn glyphs
  src/lang.rs      the Chinese/English word list

  MECHANICS.md     what Directory File copies from the original and what was
                   guessed, with the evidence for each row
  mechanics.json   the same rules as data
  tools/           the small Python helpers used to measure screenshots, and
                   make_icon.py which draws the program icon
  sample_zh/       a folder of Chinese-named files used by the screenshots

The screenshots (the shots/ folder) are left out of this archive: they are
what the program draws, and the commands above make them again.

Opening and renaming
--------------------
Double-click a file (or press Enter) to open it with its associated Windows
program. The Windows shell is called directly, so no cmd/console window
flashes first. Folders open in the same pane.

Right-clicking a file or folder shows the real Windows Shell context menu,
obtained through `IContextMenu`, so it is identical to Explorer for every file
type: zip additionally offers "Windows Explorer", rar/7z only list the
installed archivers, and third-party verbs and submenus appear unchanged. A
right-click on an unselected row selects it first, and a whole selection is
passed to the shell as one group. Our own commands are appended below a
separator: open in a new tab, copy/move to the other pane, built-in unpack for
archives, and compress to ZIP. Double-click still uses the default Windows
association.

Directory Opus-style power tools
--------------------------------
Ctrl+P opens the command palette: type a command name, shortcut or keyword
(Chinese or English) to fuzzy-filter every menu command, use Up/Down to move
and Enter to run. Ctrl+Shift+D compares the two panes as the two sides, listing
same / different / left-only / right-only by relative path; the comparison key
can be name, size, modified time, size+time or file content (streamed hash).
Tick the differing rows and sync left-to-right or right-to-left (copies
overwrite, deletes go to the Recycle Bin). The toolbar can be customised from
its wrench button - tick buttons to show, use the up arrow to reorder, restore
defaults - and the layout is saved. Details view can hide the size, type and
modified columns; widths are still draggable and double-click resets one.
Batch rename uses a ReNamer Pro style window with 18 rule types, draggable
rule and file ordering, built-in templates, .rnp preset import/export,
{meta:...} / {default(...)} template variables reading media tags, one shared
engine for preview and apply, and red highlighting for rename collisions.

Click a file once to select it, then click that same file once more (a *slow*
second click) to turn its name into an edit field; F2 does the same. A quick
double click always opens instead of renaming: the rename waits 330 ms (just
past egui's 0.3 s double-click window) and is cancelled by the second click.
While the name is being edited, double-click a word to select it, then
right-click the field for an Explorer-style text menu: Undo, Cut, Copy, Paste,
Delete and Select All. The selection survives the right-click, so Copy copies
the word you picked, and using the menu never commits the rename.

Ctrl+click adds files to the selection, Shift+click takes a range, and a drag
selects a block. The middle column's two Move buttons (right→left and
left→right) move the whole selection in that direction - including files
inside a folder that was opened in place - or, when nothing is selected,
every file and folder in the source pane. F5 / F6 still copy / move the
selection to the other pane from the keyboard and Edit menu.

Copy (Ctrl+C) and cut (Ctrl+X) put the files on the Windows clipboard, so
they can be pasted into Explorer or any other program; paste (Ctrl+V) takes
the files from the clipboard, wherever they were copied - in Explorer, in
another program, or here. Ctrl+Shift+V pastes into the other pane. Windows 11
keeps copied files in an OLE data object rather than in the plain file list
format, so the program asks the clipboard for the list in both ways.

Right-clicking an executable offers "Run as administrator". When a copy, move,
overwrite, delete, permanent delete or rename is refused with "access denied"
(for example writing into Program Files), the program offers to retry as
administrator, the way Explorer does: Windows shows the UAC prompt and a hidden
elevated copy of the program repeats the refused operation and reports the
result.

Dragging files works the same way as copying and pasting: drag the selected
files onto the other pane's list, onto a folder row, or onto a folder in the
left tree. Dragging within the same volume moves them; dragging across volumes
copies them - no modifier key needed. Files dragged in from Explorer or the
desktop follow the same rule. Dragging on blank space still draws the rubber
band to select several rows.

The desktop: 工具 > 双击桌面时打开本程序 / Tools > Open this program when the
desktop is double-clicked makes a double-click on the empty desktop open
this program with the desktop shown (the command line has
--set-desktop-handler and --restore-desktop-handler for the same thing).
The switch shows a tick when it is on and a cross when it is off. The shell
reads its handlers when it starts, so the menu has
工具 > 重启资源管理器（让设置生效）/ Restart Windows Explorer to make the
change reach the desktop.

The 46 px middle column between the two panes is split into an upper group of
operation icons (search, view, directional new folder L+📁 / R+📁, scissors
moves ←✂ / →✂, batch rename, directional select/invert L☑ / R☑ / L⇄☐ / R⇄☐)
and a lower group of document / media / picture / view icons. All icons share
a uniform 22 px height so none looks oversized next to the five-row strip,
and every icon has a hover explanation.
Five combined icons are stacked in five rows in the middle:
→📁, ←📁, ⇄📁, →⧉, ←⧉ (swap highlighted); hover any button for its
explanation and shortcut. Arrow = direction (pointing to the target side),
folder = paths/folders only, sheets = copy files, scissors = move files,
two-way arrows = swap.
The Edit menu carries the seven labelled icon commands (Left→right project,
Right→left project, Left→right copy, Right→left copy, Left→right move,
Right→left move, Swap paths), replacing the old F5 / F6 "Copy / Move to other
pane" items. Hover tooltips state source → target and whether files are
copied; copy/move first validates that the opposite pane's destination is a
real folder. The top toolbar stays on one compact row with small icons on
every button; Copy, Move and Delete are no longer on it, and Search sits next
to Fast search.

Pane linking (Edit menu, command palette, transfer strip):
  Ctrl+Shift+L / R   →📁 / ←📁 project: send the current path to the other
                     pane's display only (no file copy)
  Ctrl+Shift+→ / ←   →⧉ / ←⧉ copy: copy the left/right pane's contents into the
                     folder currently open in the other pane (selected items
                     only, or all files and folders when nothing is selected);
                     sources are preserved and conflicts open the dialog
  Ctrl+Shift+S       ⇄📁 swap: exchange the two panes' current folders
  (The Edit menu and command palette also offer "Clone left/right pane
   display to..." to clone tabs, view, sort, selection and scroll without
   modifying files on disk.)

Directional selection: the Edit menu's Select left / Select right / Invert
left / Invert right (replacing the old Select all / Invert selection items)
and the middle column's L☑ / R☑ / L⇄☐ / R⇄☐ icons target a specific pane.
They only change the selection, never files on disk.

Directional new folder: L+📁 / R+📁 in the middle column and "New folder in
left/right pane" in the Edit menu replace the single New folder button there;
each opens the name prompt in that pane's current directory (F7 / File > New
folder still creates in the active pane).

Borrowed from Oxide Explorer and Double Commander:
- Ctrl+B bookmarks/unbookmarks the active folder; bookmarks persist in
  APPDATA/DirectoryFile/bookmarks.txt and appear under the sidebar Bookmarks
  node. Each pane's status bar also shows free space on the pane's drive.
- F4 opens a built-in text editor for the selected file (up to 4 MB, text
  only) with Ctrl+S save, Save as and an unsaved-changes check.
- ZIP/JAR/TAR/TAR.GZ/TGZ/.gz archives open like folders: double-click to
  enter, Backspace to leave, F5 or Ctrl+C / Ctrl+V in another pane to extract
  selected entries.
- Ctrl+Shift+U or Tools > Disk usage analysis opens a WizTree-inspired,
  pure-Rust space analyzer: squarified treemap, folder percentage tree,
  top 1,000 largest files, file-type totals, duplicate detection (name +
  size, optionally + date or SHA-256), WizTree-style filter expressions,
  scan-time exclude patterns, per-folder rescan and CSV export. For
  scheduled audits: DirectoryFile.exe --scan <path> --export <report.csv>
  [--types-csv <types.csv>] [--exclude <filter>].
- Tools > Customize shortcuts... rebinds or disables 19 shortcuts and can
  turn on Vim h/j/k/l navigation (APPDATA/DirectoryFile/keybindings.txt).
- Tools > Operations log... shows recent file operations
  (APPDATA/DirectoryFile/operations.log).
- Toolbar > Customize... also accepts user-defined external command buttons
  using {dir}, {file} and {files} variables
  (APPDATA/DirectoryFile/user_commands.txt).

The right-click menu on an empty place reads like Explorer's: 查看 (view),
排序方式 (sort by), 刷新 (refresh), 粘贴 (paste), 新建 (new), 属性
(properties), and the commands that work on the folder. It opens both in an
empty folder and in the space under the last file.

Delete moves the files to the Recycle Bin, where they can be brought back;
Shift+Delete deletes them for good. The confirmation window says which of
the two is going to happen. Press Enter to confirm or Escape to cancel, no
mouse needed. Delete also works while a name is being edited inline: it
cancels the rename and deletes the selected file, so a slow second click never
leaves Del appearing to do nothing. Right after a delete, Ctrl+Z puts the last
deleted items back where they were without opening the bin. A permanent delete
cannot be undone, and the message says so.

The shortcuts keep working while the preview pane is open, and the keyboard
goes back to the file list as soon as a file is clicked, so a click in the
quick-filter box no longer leaves every key looking dead. The Shift key is
also read straight from Windows, so Shift+Delete is always a permanent delete
and never quietly turns into a move to the Recycle Bin. The right-click menu's
"永久删除" applies to the whole selection, just like "删除" next to it.

The folder each pane was last looking at is remembered separately in
APPDATA/DirectoryFile/last_dir_left.txt and last_dir_right.txt and opened on
the next start. If one drive or folder no longer exists, that pane opens the
Downloads folder instead of the bare user profile. The old single
last_dir.txt is still read until a pane has moved to a new folder.

"压缩为 ZIP…" in the context menu packs the selection into a zip archive
(folders keep their names inside it). A single recognised archive no longer
shows this command; multi-selections still do. The "打开终端 / Open terminal"
submenu starts Command Prompt (cmd) or PowerShell in that folder, each both
normally and as administrator (the latter via the shell's `runas` verb, so
Windows shows the UAC prompt). Executable files (exe / com / bat / cmd / msi)
also get "以管理员身份运行 / Run as administrator".

Every dialog (new folder, rename, delete, conflict, properties, path) has a
close button in the top right of its title bar, so it can be dismissed
without scrolling down to the button at the bottom.

Built-in preview (F3)
---------------------
Select a file and press F3 (or the "查看 / View" toolbar button) to open the
resizable right-hand preview dock instead of launching an external program.
Loading happens on a worker thread, so a large book or an ffmpeg conversion
never freezes the window. "跟随选中文件 / Follow selection" is on by default:
clicking another file in the list previews it immediately. Esc, the dock's ✕
button, or F3 on the same file closes it.

  Text        .txt/.md/.json/.xml/.csv/.log/.rs/... UTF-8, with a GBK/CP936
              fallback for old Chinese files; binary data falls back to a hex
              dump. Binary files show the first 2 MB.
  Images      .png/.jpg/.jpeg/.gif/.bmp/.webp/.ico/.tga, scaled to fit.
  Books       .epub (container.xml -> OPF spine -> XHTML chapters, cover),
              .docx (word/document.xml paragraphs), .cbz (zip of comic pages
              with page navigation), .pdf (lopdf text extraction, one chapter
              per page; scanned/image PDFs with no reliable text layer fall
              back to embedded page images with page navigation, first 40
              pages), .fb2/.rtf (tags stripped).
  Audio       .mp3/.wav/.flac/.ogg/.m4a/.aac/... tags + ffprobe metadata,
              keyframe/cover strip, and built-in playback: ffmpeg decodes to
              a temporary WAV on a worker thread and WinMM PlaySoundW plays
              it asynchronously. Play / Stop, elapsed time.
  Video       .mp4/.mkv/.avi/.mov/... tags + ffprobe metadata, first frame
              and 6 keyframes, and built-in silent frame playback: ffmpeg
              pipes raw RGB24 at 480x270 / 12 fps into an egui texture.
              Play frames / Stop. Sound needs "Open externally".
  Flash/SWF   Parses the SWF header (signature, version, compression, stage
              size, frame rate, frame count) and explains that Flash Player
              was discontinued in 2020 and a full ActionScript VM is not
              bundled. If Ruffle is installed a button opens the SWF there.
  Unsupported .mobi/.azw/.azw3/.chm/.djvu/.cbr/.xps/.ps say so explicitly
              instead of showing garbage; use "用系统程序打开".

Audio/video metadata and playback need ffmpeg/ffprobe on PATH; without them
the preview still shows tags and file size plus a clear message. All console
helpers are launched with CREATE_NO_WINDOW, so nothing flashes a black box.
The players stop when the window closes or the file changes (their Drop
implementations kill ffmpeg and free the temporary WAV).

Archives (right click)
----------------------
Right-clicking an archive adds three commands to the menu:

  解压到当前文件夹 / Extract here
        unpacks it into the folder that holds it
  解压到 <名字> / Extract to <name>
        unpacks it into a new folder of its own (the name is free if it is
        taken) and opens that folder when the job finishes
  使用外部解压程序 / Extract with an external program
        hands the file to 7-Zip, WinRAR or the tar that ships with Windows

Built in: .zip/.jar, .tar, .tar.gz/.tgz and a single .gz. Everything else
(.7z, .rar, .iso, .bz2, .xz) is unpacked by the outside program when one is
installed; the menu says so plainly when there is none. Extraction runs on a
worker thread with a progress line and a stop button, entries that would
escape the target folder are refused, and several selected archives are
unpacked one after the other.

Single instance
---------------
Opening the program again does not create a second window. The folder is sent
to the running window, which comes to the front and follows that folder, just
like Windows Explorer. If the small loopback port is already taken by
unrelated software, the program still launches normally.

Tree path tracing and colour by type
------------------------------------
Borrowed from XYplorer and Q-Dir. "Path tracing" highlights the whole ancestor
chain of the active folder in the left tree (auto-expanded, with component-level
matching so "UsersX" is never treated as under "Users"). "Colour by type" tints
file names by extension - images orchid, video crimson, audio teal, archives
amber, documents blue, code green, executables red, data indigo - while folders
stay neutral. On a dark theme the tints are dimmed toward the background so
they stay legible without glaring. Both have independent toggles in the toolbar.

Automatic update
----------------
The "⟳ 自动更新 / Auto update" button at the right of the menu bar (also
"检查更新… / Check for updates..." in Help and "检查更新" in the command
palette) asks GitHub and Gitee at the same time for the latest release. It
picks the newer answer, downloads DirectoryFile.exe through Windows' own
WinHTTP (system proxy and certificate store included), checks it against the
"EXE SHA256:" line of the release notes, and starts a hidden helper
(`DirectoryFile.exe --apply-update <job> <result>`). The window then exits;
the helper waits for it, renames the old program to DirectoryFile.exe.old,
copies the verified new build into place and starts it. The next launch
deletes the leftover .old file. When the program lives in a folder that needs
administrator rights (Program Files, for example) the helper is started with
the runas verb, so Windows shows the usual UAC prompt. If the running version
is already the newest, a short toast says so; download or verification
failures are explained in the dialog and can be retried. The hidden helper
mode is handled before any window, registry cleanup or single-instance check.

Default file manager (removed)
------------------------------
The old "设置为默认资源管理器 / Set as the default file manager" feature is
gone. It wrote per-user shell keys for folders, drives and "This PC" under
HKEY_CURRENT_USER\Software\Classes, and those overrides shadowed Explorer's
own open verb: every folder then opened in a fresh window, even after the
old "Restore Windows Explorer" entry wrote Explorer's command back into the
same keys. The --set-default / --restore-default options are gone too and
now just print a notice.

On start the program now removes that leftover: the three per-user `open`
verbs (Directory, Directory\Background, Drive), the "This PC" open command,
and the "open" default verb value - but only while each still holds what the
old feature wrote (Explorer's own command or a command pointing at
DirectoryFile.exe). Registry values are never written, and other programs'
verbs under the same keys are left alone. Nothing else in the program
changes the shell registry.

System directory visibility
---------------------------
Tools > System directory visibility... opens two checkbox groups: navigation
tree places (Desktop, Documents, Downloads, Pictures, Music, Videos, local
disks, Recycle Bin, Network) and disk system directories (Windows, Program
Files, $Recycle.Bin, System Volume Information, Unix system folders, plus any
custom absolute paths you add). A checked directory is visible together with
all of its subdirectories; an unchecked directory hides its entire subtree.
Settings apply immediately and are saved in system_dirs.txt.

Cross-platform and Xinchuang (since v0.1.62)
--------------------------------------------
The same source builds on Windows, Linux (including Kylin, UOS and openEuler,
with UKUI / DDE / GNOME / KDE desktops) and macOS, on x86_64 (Zhaoxin / Hygon),
aarch64 (Kunpeng / Feiteng) and loongarch64 (Loongson). Linux needs X11 /
Wayland and GTK development libraries (see README.md). CI runs cargo check
and cargo test on all three systems plus cross-checks for aarch64 and
loongarch64.

On Linux and macOS the Recycle Bin follows the FreeDesktop Trash spec
(~/.local/share/Trash) or ~/.Trash on macOS; clipboard file exchange uses
text/uri-list (wl-copy / xclip), "Open with" reads xdg-mime and .desktop
files, and terminals / elevation / native file pickers use the desktop's own
tools. Settings are stored in %APPDATA%\DirectoryFile on Windows and
$XDG_CONFIG_HOME/DirectoryFile (default ~/.config/DirectoryFile) on Unix.
Windows-only features (auto-update, Win+E / Explorer shell replacement, UAC,
IME subclassing) are cleanly disabled on Unix.

Run "rustc --edition 2021 -O tools/package_linux.rs -o package_linux && ./package_linux" on the target Linux architecture after
"cargo build --release" to produce dist/linux/directoryfile.desktop, a .deb
package (Kylin / UOS / Debian) and directoryfile.spec for rpmbuild (openEuler
/ Kylin RPM).

The manual
----------
F1, or 帮助 / Help > 关于 Directory File, opens the manual in a window.
It is written twice - Chinese and English - and the window shows the one that
matches the language chosen in the menu, changing with it while the window is
open. The window has a close button in its title bar.

Searching
---------
In the search window (Alt+F7) the name field starts the search when Enter is
pressed; the location field and the "containing text" field do the same. The
button is still there for the times when the mouse is the faster way.
