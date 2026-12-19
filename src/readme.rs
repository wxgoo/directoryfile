//! The text the About window shows.
//!
//! It is written twice - once in Chinese, once in English - and the window
//! picks the one that matches the language chosen in the menu, so switching
//! the language changes the text while the window is open.

use crate::lang::Lang;

const ZH: &str = r#"Directory File — 双栏文件管理器
====================================

这是什么
--------
一个左右两栏的文件管理器，左边是文件夹树，中间是命令列，右边是两个
可以并排的文件窗格。窗口、列表和图标都是程序自己画的，不依赖资源管理器。

两个窗格
--------
· 每个窗格都有自己的路径、标签页、排序和展开状态，互不干扰。
· 地址栏每一段都可以点击跳转；段旁边的小箭头会列出它下面的子目录。
· 鼠标停在哪个窗格，工具栏和中栏的按钮就作用在哪个窗格上。

快捷键
------
F2            重命名（在列表里就地改名）
F3            右侧打开内置预览窗格（再按一次关闭）
F5 / F6       复制 / 移动选中的项目到另一窗格
F7            新建文件夹
Alt+Enter     查看属性
Ctrl+A        全选
Ctrl+C / X    复制 / 剪切
Ctrl+V        粘贴
Delete        删除（默认进回收站；Shift+Delete 永久删除）
Ctrl+Z        撤销最近一次删除，从回收站还原到原位置
Backspace     返回上一级
Alt+← / →     后退 / 前进
Ctrl+R        刷新
Ctrl+E        计算文件夹大小
Ctrl+Shift+L  左窗格跟随右窗格（同步目录）
Ctrl+Shift+R  右窗格跟随左窗格（同步目录）
Ctrl+Shift+S  左右窗格对调
Ctrl+Shift+A  批量音频标签
Ctrl+M        批量重命名
F1            关于本程序（就是这份说明）

选区
----
单击选中，Ctrl+单击加选，Shift+单击选一段，在空白处拖动框选。展开的文件夹里的
文件同样算在选区里，复制和移动会带上它们。

拖动文件
--------
把选中的文件拖到另一窗格、文件夹行或左侧树的文件夹：同一磁盘内是移动，
跨磁盘是复制，不需要按任何键。从资源管理器或桌面拖进来的文件也按同样的
规则处理。空白处拖动仍是框选。鼠标旁的小标签会实时显示「移动」或「复制」。

内置预览（F3）
--------------
右侧会停靠一个可调宽度的预览窗格，并跟随当前选中的文件。
文本、Markdown、代码（UTF-8，GBK 自动识别，二进制回退十六进制）、图片、
EPUB / DOCX / CBZ / PDF、音频、MP4 等视频、SWF 都在里面。
扫描版 PDF 会直接显示页面图像，并可以翻页。

压缩包
------
右键压缩包有三条命令：解压到当前文件夹、解压到同名文件夹、使用外部解压
程序。ZIP / TAR / TAR.GZ 内置解压，7Z / RAR / ISO 交给 7-Zip、WinRAR 或
系统自带的 tar。

单实例
------
再次双击 exe 时不会开出第二个窗口：已有窗口会被激活，并跳转到那个文件夹，
和 Windows 资源管理器一致。

左右窗格分别记忆
----------------
左窗格和右窗格各自记住最后停留的文件夹，下次启动分别恢复，不再被另一个窗格覆盖。
某个目录被删除或盘符消失时，只有对应窗格退回「下载」目录。

自动更新
--------
菜单栏右侧的「⟳ 自动更新」按钮（或命令面板里的「检查更新」）会同时查询
GitHub 与 Gitee 上本项目的最新发布，自动挑选较新的版本，下载
DirectoryFile.exe 并按发布说明里的 SHA-256 校验；确认无误后由内置的更新
助手等待窗口退出、把旧程序改名为 .old、放入新版本并重新启动。程序位于
Program Files 等需要管理员权限的目录时会弹出 UAC 提示。下载或校验失败会
在对话框里说明原因；已经是最新版本时只提示一句。

路径追踪与类型着色
------------------
借鉴 XYplorer 与 Q-Dir。左侧树会高亮当前目录的完整祖先链（自动展开，按目录
组件匹配，不会把 UsersX 当成 Users 的子目录）。文件名按扩展名着色：图片紫、
视频玫红、音频青、压缩包橙、文档蓝、代码绿、可执行红、数据靛蓝；文件夹保持
中性色。深色主题下着色会自动压暗，清晰但不刺眼。工具栏「路径追踪」「类型着色」
两个按钮可分别开关。

右键菜单
--------
文件行和空白处的右键菜单都是自绘的。可执行文件（exe / com / bat / cmd /
msi）有「以管理员身份运行」；「打开终端」子菜单可以在当前文件夹打开
命令提示符 (cmd) 或 PowerShell，两种都分别有普通和「以管理员身份」两个
入口（后者会弹 UAC 提示）。

主题
----
五种内置风格：苹果现代（默认，macOS Sequoia 浅色）、Win11 云母、
明亮青绿半透明、现代暖灰、暗夜。
另外还有“跟随系统”和“按时间切换”两种自动模式（晚上七点到早上七点自动
变暗）。在“查看 > 主题风格”里切换，选择会被记住。
"#;

const EN: &str = r#"Directory File - a two-pane file manager
==================================================

What this is
------------
A file manager with two panes, a folder tree on the left and a column of
commands in the middle. Everything is drawn by the program itself; it does
not use Windows Explorer.

The two panes
-------------
* Each pane has its own path, tabs, sorting and expansion state.
* Every part of the address bar is a button that jumps there; the little
  arrow next to a part lists the folders below it.
* The toolbar and the middle column work on the pane under the mouse.

Keys
----
F2            rename in place
F3            open the preview dock on the right (press again to close)
F5 / F6       copy / move the selection to the other pane
F7            new folder
Alt+Enter     properties
Ctrl+A        select all
Ctrl+C / X    copy / cut
Ctrl+V        paste
Delete        delete (to the Recycle Bin; Shift+Delete deletes for good)
Ctrl+Z        undo the last delete, restoring it from the Recycle Bin
Backspace     up one folder
Alt+Left/Right  back / forward
Ctrl+R        refresh
Ctrl+E        calculate folder sizes
Ctrl+Shift+L  mirror the right folder into the left pane
Ctrl+Shift+R  mirror the left folder into the right pane
Ctrl+Shift+S  swap the two panes
Ctrl+Shift+A  audio tags
Ctrl+M        batch rename
F1            about this program (this text)

Selecting
---------
Click to select, Ctrl+click to add, Shift+click for a range, drag the blank
space for a block. Files inside a folder that was opened in place are part of
the selection too, and copy and move take them along.

Dragging files
--------------
Drag selected files onto another pane's file list, onto a folder row, or onto
a folder in the left tree: dragging within the same volume moves them, while
dragging across volumes copies them - no modifier key needed. Files dragged in
from Windows Explorer or the desktop follow the same rule. Dragging on blank
space still draws the selection rectangle. A small label follows the pointer
showing how many items are being dragged and whether it is a move or copy.

Built-in preview (F3)
---------------------
A resizable preview dock opens on the right and follows the selected file.
Text, Markdown, code (UTF-8 with a GBK fallback, hex dump for binary),
images, EPUB / DOCX / CBZ / PDF, audio, MP4 and other video, and SWF are all
read inside the program. A scanned PDF shows its page images and can be
flipped page by page.

Archives
--------
Right-click an archive for "Extract here", "Extract to <name>" and "Extract
with an external program". ZIP, TAR and TAR.GZ are unpacked by the program;
7Z, RAR and ISO are handed to 7-Zip, WinRAR or the tar that ships with
Windows.

Single instance
---------------
Opening the program again does not create a second window: the running window
is brought forward and follows that folder, just like Windows Explorer.

Each pane remembers its folder
------------------------------
The left and right panes remember their own last folder and restore it
separately on the next start. If one folder is deleted or its drive is gone,
only that pane falls back to Downloads.

Automatic update
----------------
The "⟳ Auto update" button at the right of the menu bar (or "Check for
updates" in the command palette) asks both GitHub and Gitee for this project's
latest release, picks the newer one, downloads DirectoryFile.exe and checks it
against the SHA-256 printed in the release notes. A small built-in helper then
waits for the window to exit, renames the old program to .old, puts the new
build in its place and starts it. When the program lives in a folder that
needs administrator rights, such as Program Files, Windows shows the UAC
prompt. Download or verification failures are explained in the dialog; when
the running version is already the newest, a single line says so.

Tree path tracing and colour by type
------------------------------------
Borrowed from XYplorer and Q-Dir. The left tree highlights the whole ancestor
chain of the active folder (auto-expanded, component-level matching so "UsersX"
is never treated as under "Users"). File names are tinted by extension: images
orchid, video crimson, audio teal, archives amber, documents blue, code green,
executables red, data indigo; folders stay neutral. Dark themes dim the tints
so they stay legible without glaring. Two toolbar toggles control them.

Context menu
------------
File rows and empty space share one self-drawn context menu. Executable files
(exe / com / bat / cmd / msi) get "Run as administrator". The "Open terminal"
submenu can start Command Prompt (cmd) or PowerShell in the current folder,
each both normally and as administrator (the latter shows the UAC prompt).

Themes
------
Five styles are built in: macOS Sequoia light (the default - a clean, bright
light scheme), Windows 11 Mica, Bright light (bright teal on a translucent
surface), Modern warm grey and Dark night, plus two automatic modes that follow
Windows and the clock (dark from 19:00 until 07:00). Pick one under "View >
Theme"; the choice is remembered.
"#;

/// The text for the given language.
pub fn text(lang: Lang) -> &'static str {
    match lang {
        Lang::Zh => ZH,
        Lang::En => EN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_are_written_and_differ() {
        assert!(ZH.contains("双栏文件管理器"));
        assert!(EN.contains("two-pane file manager"));
        assert_ne!(ZH, EN);
        assert!(ZH.lines().count() > 20, "the Chinese text is complete");
        assert!(EN.lines().count() > 20, "the English text is complete");
    }

    #[test]
    fn the_language_picks_the_text() {
        assert_eq!(text(Lang::Zh), ZH);
        assert_eq!(text(Lang::En), EN);
    }
}
