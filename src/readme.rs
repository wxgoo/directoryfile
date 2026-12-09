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

默认资源管理器
--------------
“工具 > 设置为默认资源管理器”会让 Windows 双击文件夹时用本程序打开，
右键菜单里的条目叫 “Directory File”。“恢复 Windows 资源管理器”可以还原。
也可以在命令行用 --set-default 和 --restore-default。

主题
----
七种内置风格：冷灰蓝、暗夜、暖米黄、XP 复古、抹茶绿、Opus 经典银蓝，
以及明亮浅色（通透浅色，工具栏与侧栏半透明透出桌面壁纸，文件列表保持清晰）。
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

Default file manager
--------------------
"Tools > Set as the default file manager" makes Windows open folders with
this program; the entry in the Explorer context menu is called "Directory
File". "Restore Windows Explorer" puts it back: it writes the proper folder
command with the %1 path argument and refreshes the Shell, so a double-click
opens the folder you clicked instead of the previous window. The same two
commands are available on the command line as --set-default and
--restore-default.

Themes
------
Seven styles are built in: Cool grey-blue, Dark night, Warm beige,
Windows XP (Luna), Matcha green, Directory Opus and Bright light (an airy
light theme with translucent chrome that lets the desktop wallpaper show
through), plus two automatic modes that follow Windows and the clock (dark
from 19:00 until 07:00). Pick one under "View > Theme"; the choice is remembered.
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
