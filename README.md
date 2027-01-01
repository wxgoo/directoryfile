<div align="center">

<img src="docs/icon.png" width="96" alt="Directory File">

# Directory File

**一个用 Rust + eframe/egui 写的跨平台双栏文件管理器：Windows / Linux（含信创）/ macOS**
*A cross-platform two-pane file manager for Windows / Linux (incl. domestic CPUs & OS) / macOS, written in Rust with eframe/egui*

[English](#english) · [功能](#功能-features) · [截图](#截图-screenshots) · [编译](#编译-building) · [主题](#主题-themes)

</div>

---

## 简介

Directory File（内部代号 **FilePilot**）是一个**双栏**文件管理器：左边是文件夹树，
中间是一条命令栏，右边是文件列表。目标是把经典 Windows 文件管理器的那些好用之处
——地址栏每一段都能点、回收站能还原、批量改名带预览、预览区能翻页——重新做一遍，
并且不依赖任何外部程序。

* **纯 Rust 实现**，界面用 eframe/egui 0.31，没有 C++/MFC，也没有 WebView。
* **不装第三方东西也能干活**：解压 zip/tar/tar.gz、读 EPUB/DOCX/PDF/CBZ、算 MD5、
  改媒体标签（音频/视频）、批量改名、写 CSV 导出清单，全部内置。
* **和 Windows 好好相处**：剪贴板互通（可以在资源管理器里复制、在这里粘贴）、
  删除进回收站可还原；对可执行文件右键可直接「以管理员身份运行」；复制/移动/覆盖、
  删除/永久删除、重命名遇到需要管理员权限的位置（如 Program Files）会提示并以管理员身份
  重试（UAC），在隐藏的管理员进程中完成。
* **一键自动更新**：菜单栏的「⟳ 自动更新」同时查询 GitHub 与 Gitee 的最新发布，
  自动下载、校验 SHA-256、替换旧程序并重启。

## 功能 Features

| | |
|---|---|
| **双栏 + 文件夹树** | 「此电脑」为根，下面是桌面/文档/下载/图片、磁盘、回收站、网络；双击树节点展开并打开；点某个磁盘只展开它，其余磁盘及其已展开子目录自动收起；**树节点右键菜单**：打开 / 在新标签页中打开 / 展开折叠、新建文件夹、打开终端、加入或移除书签、从快速访问移除、复制路径、重命名、删除、永久删除、属性、压缩为 ZIP、在资源管理器中显示（所有命令都作用于右键的那个目录，不影响文件窗格里的选中项；虚拟节点只提供展开/折叠，回收站只提供打开） |
| **路径追踪 + 类型着色** | 借鉴 XYplorer / Q-Dir：左侧树**高亮当前目录的完整祖先链**（自动展开，组件级匹配不会串到 `UsersX`）；文件名**按扩展名着色**（图片紫、视频玫红、音频青、压缩包橙、文档蓝、代码绿、可执行红、数据靛蓝），文件夹保持中性色；深色主题下着色自动压暗不刺眼。工具栏「路径追踪」「类型着色」按钮可独立开关 |
| **记住上次目录** | 左右窗格分别记住各自上次停留的文件夹，下次启动各自恢复；盘符或目录已不存在时该窗格自动打开「下载」目录，而不是用户主目录 |
| **窗格投射、复制、移动与交换** | 中间 46px 图标列分上下两组，所有图标统一 22px 高、视觉大小一致（操作类：搜索、查看、定向新建 `L+📁 · R+📁`、移动 `←✂` / `→✂`、批量改名、定向全选/反选 `L☑ · R☑ · L⇄☐ · R⇄☐` / 类型视图类），正中竖排 5 行组合图标按钮 `→📁 · ←📁 · ⇄📁 · →⧉ · ←⧉`（交换图标蓝色高亮），每个图标悬停显示文字说明；箭头表方向，📁 表路径/目录、⧉ 表复制、✂ 表移动、⇄ 表交换；投射 `→📁` / `←📁`（**Ctrl+Shift+L / R**）只让目标窗格跳转到源窗格当前目录、不复制文件；复制 `→⧉` / `←⧉`（**Ctrl+Shift+→ / ←**）把选中文件复制到目标窗格打开的目录、不选则全复制，源文件保留、同名弹冲突对话框；移动 `→✂` / `←✂` 从左往右移 / 从右往左移，不选则全移；交换 `⇄📁`（**Ctrl+Shift+S**）对调两侧路径；「编辑」菜单中 7 个带文字与组合图标的命令（左→右 投射、右→左 投射、左→右 复制、右→左 复制、左→右 移动、右→左 移动、左右路径交换）替换原 F5 / F6「复制到另一窗格 / 移动到另一窗格」，tooltip 写明「源→目标」与是否复制文件，复制/移动前校验对侧目标目录是否有效；顶部已取消「复制 / 移动 / 删除」，「搜索」紧邻「全盘搜索」；「克隆窗格显示状态」（克隆标签页/视图/排序/选中/滚动，不改磁盘）保留在「编辑」菜单与命令面板；「编辑」菜单还以「左全选 / 右全选 / 左反选 / 右反选」替换原全选、反选，对应图标 `L☑ · R☑ · L⇄☐ · R⇄☐` 在中栏上组，仅改变选中状态、不改动文件；「编辑」菜单另提供「左新建文件夹 / 右新建文件夹」，对应中栏 `L+📁 · R+📁` 替换原单一「新建」按钮，分别在左右当前目录新建文件夹（F7 与「文件 > 新建文件夹」仍在活动窗格新建）。也见于窗格右键菜单和命令面板；顶部工具栏保留紧凑的一行带图标按钮 |
| **单实例** | 再次双击 exe 或从资源管理器打开文件夹不会开出第二个窗口：已有窗口会被激活并跳转到该文件夹；像资源管理器一样，双击多个文件夹始终只有一个窗口 |
| **快速访问与书签** | 左侧导航树最上方的「快速访问」节点，启动时读取**最近访问的 4 个目录**并固定整个会话（运行中不跳动，重启后重新读取）；每项只显示最后一级目录名、无下级展开，点击只在文件窗格打开内容、左侧树不跳动；地址栏小箭头只列当前文件夹的子目录。下方「书签」持久化收藏目录（**Ctrl+B** 收藏/取消收藏，最多 100 项，存于 `%APPDATA%\DirectoryFile\bookmarks.txt`），重启后保留；快速访问项与书签项也可右键「从快速访问移除」/「从书签移除」，任意树文件夹右键即可「加入书签」 |
| **状态栏磁盘余量** | 每个窗格底部状态栏除项目数、总大小与选中项大小外，还显示所在磁盘剩余空间（借鉴 Oxide Explorer） |
| **系统目录可见性开关** | 「工具 → 系统目录可见性…」分两组勾选控制：导航树特殊文件夹（桌面、我的文档、下载、图片、音乐、视频、本地磁盘、回收站、网络；我的文档/下载默认可见）与磁盘系统目录（`Windows`、`Program Files`、`$Recycle.Bin`、`System Volume Information`、Unix 系统目录等），另可添加自定义绝对路径。**勾选的目录及其全部子目录均可见，取消勾选则隐藏整棵子树**；即时生效并持久化到 `system_dirs.txt` |
| **回收站** | 树里的回收站列出所有盘的内容，可**还原**、**永久删除**、**清空**；删除默认进回收站，Shift+Delete 才是永久删；确认框按 Enter 确认、Esc 取消，选中文件后 Del 可直接删除（重命名时也能删） |
| **快捷键不再失灵** | 预览窗开着时快捷键照常可用；焦点停在过滤框里时点一下文件列表就把键盘还给列表，不会再出现「按了键什么也没发生」；Shift 状态同时向 Windows 查询（`GetAsyncKeyState`），**Shift+Delete 一定是永久删除**，不会退化成普通删除；右键菜单里的「永久删除」作用于**整个选中集**，和旁边的「删除」一致 |
| **自动更新** | 菜单栏右侧的「⟳ 自动更新」按钮（也见于「帮助 > 检查更新…」和命令面板）：同时查询 GitHub 与 Gitee 的最新发布，自动挑选较新的版本，经系统自带的 WinHTTP 下载 `DirectoryFile.exe` 并按发布说明里的 SHA-256 校验；由隐藏的更新助手在窗口退出后把旧程序改名为 `.old`、放入新版本并重新启动（下次启动自动清理 `.old`）。程序位于 Program Files 等受保护目录时会弹 UAC 提权；已是最新版本只提示一句，下载/校验失败在对话框说明原因并可重试 |
| **撤销删除** | 删除后按 **Ctrl+Z** 直接把最近一次删的项目还原到原位置（不用打开回收站）；永久删除会提示无法撤销 |
| **剪贴板互通** | 复制/剪切写到系统剪贴板（含剪切标记），粘贴能从资源管理器、其它程序取文件 |
| **鼠标拖放** | 把选中的文件拖到另一窗格、文件夹行或左侧树的文件夹：**同一磁盘内移动、跨磁盘复制**，无需按键；从资源管理器/桌面拖进来也按同盘/跨盘规则处理；空白区域拖动仍是框选多选 |
| **右键菜单** | 全应用统一的**自绘右键菜单**（文件行与空白处行为一致，不会一会儿一个样）：打开、打开方式、复制/剪切/粘贴、复制到/移动到另一窗格、就地改名、删除、永久删除、复制路径、反选、压缩为 ZIP、解压到此处/同名文件夹/外部程序、「打开终端」子菜单（cmd / PowerShell，各有普通与**以管理员身份**入口）、在文件管理器中显示、属性(Alt+Enter)；可执行文件（exe/com/bat/cmd/msi）有「**以管理员身份运行**」。空白处的「**新建**」子菜单提供文件夹、ZIP 压缩文件、BMP 图像、Word / Excel / PowerPoint 文档、PDF 文档与文本文档，Office / PDF / BMP / ZIP 均生成可直接打开的有效文件并自动进入原地重命名。多选时整组生效；右键未选项会先选中 |
| **打开方式** | 右键「打开方式」列出当前格式注册的关联程序并**直接按程序启动**（不经过 Windows 的“选择应用”对话框，不会跳系统设置）；「选择其他应用…」打开本程序自带的程序选择框。压缩包隐藏该项，改用内置/外部解压命令 |
| **与 Shell 兼容的路径** | 交给系统的一切路径都是普通 Windows 路径：去掉 `canonicalize()` 带来的 `\\?\` 前缀并正确加引号，因此「在文件管理器中显示」「打开」「在此处打开命令行」「用外部程序解压」都能真正生效（Explorer、cmd、7-Zip/WinRAR 都不认这个前缀） |
| **命令面板** | **Ctrl+P** 打开，输入命令名/快捷键/关键字即时模糊搜索（中英文皆可），↑↓ 选择、Enter 执行、Esc 关闭；覆盖文件、编辑、视图、转到、工具、选项的全部命令 |
| **对比与同步** | **Ctrl+Shift+D** 把左右窗格当作两侧对比：按相对路径列出「相同/不同/仅左/仅右」，比较方式可选名称、大小、时间、大小+时间或**文件内容**（流式哈希）；勾选差异行后一键左→右或右→左同步（复制覆盖、删除进回收站） |
| **可配置工具栏/列/外部命令** | 工具栏「自定义…」勾选显示/隐藏按钮、↑ 调整顺序、恢复默认，布局存盘；详细视图可选择显示/隐藏「大小、类型、修改时间」列，列宽仍可拖动、双击复位；同一窗口可添加自定义外部程序按钮（支持 `{dir}` / `{file}` / `{files}` 变量，存于 `user_commands.txt`，借鉴 Double Commander） |
| **自定义快捷键与 Vim 键位** | 「工具 → 快捷键设置…」可重绑或禁用 19 项常用命令、恢复默认，并可开启 Vim `h/j/k/l` 导航，配置存于 `keybindings.txt` |
| **操作日志** | 「工具 → 操作日志…」查看/刷新/清空最近的文件操作记录（含时间与路径），存于 `operations.log`，最多 2000 行 |
| **F4 内置文本编辑器** | <kbd>F4</kbd> 打开选中文本文件（≤4 MB、非二进制），等宽代码编辑框带行号，支持 Ctrl+S 保存、另存为与未保存确认 |
| **压缩包当目录浏览** | 双击 ZIP/JAR/TAR/TAR.GZ/TGZ/.gz 像文件夹一样浏览内部条目与子目录，可继续深入与返回；选中包内项目按 F5 或 Ctrl+C/Ctrl+V 提取到另一窗格当前目录，路径经越界校验 |
| **就地改名** | F2 直接在列表里改名字，不弹窗；编辑时双击选中一个词后右键，弹出与资源管理器一致的文本菜单（撤销 / 剪切 / 复制 / 粘贴 / 删除 / 全选），右键不清除选区，复制即得选中词、菜单操作不会提交改名；多选可批量改名（ReNamer Pro 风格布局）：顶部 文件 / 预设 / 设置 / 帮助 菜单与工具栏（添加文件、添加文件夹、预览、重命名、撤销），中间上方「规则」表格（#、规则、说明，可拖动 # 排序、启用/停用、双击或「编辑规则」打开「添加规则」窗口——左侧规则类型列表 + 右侧配置面板 + 实时示例），下方「文件」表格（状态、名称、新名称、错误信息，可拖动 ≡ 调整文件顺序，影响序号/逐个输入）；内置「常用模板」（含去除开头序号 001-/1./1、/(1)/第1集、序号前缀、纯序号、日期前缀、按标签命名、去括号、空格/下划线互换、中文转拼音、统一小写、清理非法字符等），支持保存命名方案与 **导入/导出 `.rnp` 方案文件**，18 类规则，预览与执行共用同一引擎 |
| **预览区** | F3 打开预览窗：图片、文本、Markdown、EPUB、DOCX、PDF、CBZ、音频（播放与标签编辑）；视频信息读取 |
| **媒体标签（音频/视频）** | 音频 MP3 / WAV / M4A / M4B / FLAC / **OGG / OGA / Opus**，视频 **MP4 / M4V / MOV / MKV / WEBM / MKA / AVI**（大文件流式读写，不整文件载入内存）；批量查看、编辑、删除标签与**自定义字段**、**封面预览/替换/删除** |
| **内置解压** | zip/jar、tar、tar.gz/tgz、单个 .gz 直接解，7z/rar/iso 交给外部程序 |
| **压缩打包** | 右键「压缩为 ZIP…」，文件夹在压缩包里保留目录结构；已是压缩包的文件不再显示该项（多选时保留） |
| **查找** | Alt+F7 按名字/大小/时间过滤；结果可批量改名或复制 |
| **全盘极速搜索** | **Ctrl+F** 打开，与「工具 → 全盘极速搜索…」/ 工具栏「全盘搜索」/ 命令面板一致。**默认手动更新，不后台实时扫盘**：启动时不加载索引、不启动扫描线程；打开搜索窗口时仅加载上次缓存快照（`%APPDATA%\DirectoryFile\fast_index\index.dat`），关闭窗口即释放索引内存，适合小内存与机械硬盘。窗口明确分为**「搜索范围区」**与**「索引范围区」**：索引为全盘快照，状态栏显示当前「索引盘」；「索引范围区」的「更新范围」可选全部磁盘或单个盘符，点一次「更新索引」执行一次增量扫描（可随时「停止更新」），单盘更新只刷新该盘并合并进全盘快照、不影响搜索范围，扫描期间降低线程优先级；机械盘自动改为单线程顺序枚举以避免磁头反复寻道，SSD 保持并行；可选勾选「自动更新索引」（默认关闭）。「搜索范围区」独立于更新范围，可选**全部磁盘 / 指定盘 / 指定目录（可输入路径或取活动窗格）/ 活动窗格（随主窗口同步）**，并勾选「包含文件夹」「区分大小写」。输入关键字后按 **Enter** 立即搜索（或稍候自动显示结果，中文输入法上屏即时触发；按 **Tab** 切到结果列表用 ↑↓/Enter 导航），结果列表支持鼠标滚轮 / 滚动条浏览，点击「名称 / 目录 / 修改时间 / 类型 / 大小」列标题可升降序排序；复选框或 Ctrl+单击 / Shift+单击 / Ctrl+A 批量多选，结果支持打开、定位到窗格、在资源管理器中显示、复制到另一窗格（F5）、移动到另一窗格（F6）、删除（进回收站，可 Ctrl+Z 撤销）/永久删除（Shift+Del）、复制路径、属性；需要清空重建时用「重建索引」。管理员模式可用 NTFS USN 变更日志加速更新；顶部菜单栏右侧「⬆ 管理员模式 / ⬇ 切回普通模式」可一键相互切换（自动重启释放单实例端口）；搜索窗口标题与状态栏标明「手动更新索引」或「低频自动更新索引」，状态栏管理员/普通模式按钮也可直接点击切换 |
| **磁盘占用分析（借鉴 WizTree）** | **Ctrl+Shift+U** 或「工具 → 磁盘占用分析…」打开：纯 Rust 多线程扫描（Windows 通过 `GetCompressedFileSizeW` 取簇对齐占用、Unix 取 `st_blocks×512`，按卷/设备号与文件索引/inode 去重硬链接），提供 squarified 矩形树状图（双击下钻、按类型着色）、文件夹占比树、Top 1000 大文件、扩展名占用排行、重复文件检测（同名+大小 / 再加修改日期 / 可选 SHA-256 内容校验）、WizTree 风格表达式过滤（`>=500m`、`a>=100m`、`>=today-7`、`>NOW-1h`、`pathlen>200`、`|` 或、`!` 非、正则）、扫描期排除过滤器、选中文件夹局部重扫、CSV 与类型汇总导出；右键可直接打开、定位、删除、看属性、复制路径或在资源管理器中显示。命令行 `--scan` 支持无窗口批量导出磁盘巡检报表；v0.1.67 修复重复文件页 SHA-256 校验的小栈溢出、树状图面积归一与列表列宽对齐，工具窗口在半透明主题下使用不透明背景 |
| **右键文本菜单全覆盖（v0.1.68）** | **路径地址栏**（面包屑与编辑态）、筛选/搜索框、磁盘占用过滤器、新建/重命名/路径对话框、F4 编辑器、快捷键与批量重命名等全部输入框支持右键「撤销 / 剪切 / 复制 / 粘贴 / 删除 / 全选」，保留右键前的选区；地址栏另有「复制地址 / 粘贴并转到 / 编辑地址」，只读文本预览支持「复制全部」 |
| **导出清单** | 把当前目录导成 CSV，交给 Excel 之类的工具 |
| **主题** | **苹果现代（默认，macOS Sequoia 浅色）**、**Win11 云母**、明亮青绿半透明、现代暖灰、暗夜，外加跟随系统/按时间切换 |
| **使用手册与打赏** | 「关于 → 使用手册…」或命令面板 `manual` 打开树形目录 + 内嵌 HTML 渲染的使用手册（`docs/manual_zh.html` / `docs/manual_en.html` 中英文完整功能与快捷键指南，可筛选目录、折叠章节、上一节/下一节跳转）；「打赏」按钮与「关于」并列在顶部菜单栏，独立显示支付宝 / 微信收款码，打赏完全自愿 |
| **其它** | 缩略图、标签页、批量重命名（ReNamer Pro 风格，18 类规则）、属性、哈希、媒体标签（音频/视频）、媒体库、书签 |

## 截图 Screenshots

苹果现代主题（macOS Sequoia 浅色，默认）：

![苹果现代主题](docs/screenshot-mac.png)

Win11 云母主题：

![Win11 云母主题](docs/screenshot-win11.png)

明亮青绿半透明主题：

![明亮主题](docs/screenshot-bright.png)

## 编译 Building

需要 Rust（<https://rustup.rs>）：

```bash
git clone https://github.com/wxgoo/directoryfile.git
cd directoryfile
cargo build --release          # Windows: target/release/DirectoryFile.exe
                               # Linux / macOS: target/release/DirectoryFile
cargo test                     # 368 个单元测试（含 3 项联网实测，默认忽略）
```

Linux 需要 X11 / Wayland 与 GTK 开发库（用于标题栏、原生对话框与打开方式）：

```bash
sudo apt-get install pkg-config libxkbcommon-dev libwayland-dev \
  libx11-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libgtk-3-dev fonts-noto-cjk
```

命令行参数：

```
DirectoryFile[.exe] [文件夹] [--theme mac|win11|bright|warm|dark|system|time]
                             [--lang zh|en] [--screenshot 输出.png]
DirectoryFile[.exe] --scan <盘符或目录> --export <清单.csv> [--types-csv <类型.csv>] [--exclude <排除过滤>]
```


### 跨平台与信创适配

从 v0.1.62 起，同一套 Rust 代码可在 **Windows、Linux（含银河麒麟、统信 UOS、openEuler）与 macOS** 上编译运行，
覆盖 **x86_64（兆芯 / 海光）、aarch64（鲲鹏 / 飞腾）、loongarch64（龙芯）** 架构，适配 UKUI / DDE / GNOME / KDE 桌面。
CI 在三个系统执行 `cargo check --all-targets` 与 `cargo test --locked`，并交叉检查 `aarch64-unknown-linux-gnu`
与 `loongarch64-unknown-linux-gnu`。

| 能力 | Windows | Linux / 信创 | macOS |
|---|---|---|---|
| 双栏、标签、预览、批量改名、内置压缩与解压、压缩包当目录浏览、书签、快捷键、操作日志、F4 编辑器 | ✅ | ✅ | ✅ |
| 回收站 | `$Recycle.Bin` | FreeDesktop Trash（`~/.local/share/Trash`，与 UKUI / DDE / GNOME / KDE 互通） | `~/.Trash` |
| 系统剪贴板文件互通 | CF_HDROP | `text/uri-list`（wl-copy / xclip） | `osascript` 文件 URI |
| 打开方式 / 终端 / 提权 | 注册表 / cmd / PowerShell / UAC | `xdg-mime` + `.desktop` / 常见终端 + `pkexec` | `open -a` / `osascript` |
| 原生文件选择框 | Win32 对话框 | `zenity` / `kdialog` | `osascript` |
| 磁盘余量与主题检测 | 盘符 / 注册表 | `/proc/mounts` + `df` / GTK 设置 | `df` / `defaults` |
| 自动更新、Win+E、Explorer 右键接管、UAC、IME 子类化 | ✅ | 干净降级（不启用注册表与 UAC 能力） | 干净降级 |

Linux / 信创打包（在目标架构上先 `cargo build --release`）：

```bash
rustc --edition 2021 -O tools/package_linux.rs -o package_linux && ./package_linux
# 生成 dist/linux/directoryfile.desktop、directoryfile_<版本>_<架构>.deb
# 与 dist/linux/directoryfile.spec（rpmbuild -bb 可构建 openEuler / 麒麟 RPM）
```

**v0.1.68 各平台发行包随 Release 一并发布**（GitHub / Gitee 同名，v0.1.63 起提供全平台包）：

| 平台 | 文件 |
|---|---|
| Windows | `DirectoryFile.exe`、`FilePilot-exe-win-x64.zip`（含手册与截图） |
| Linux x86_64 | `directoryfile_0.1.68_amd64.deb`、`DirectoryFile-v0.1.68-linux-x86_64.tar.gz`、`directoryfile-0.1.68-rpm.spec`、`directoryfile-0.1.68.desktop` |
| Linux aarch64（鲲鹏 / 飞腾） | `DirectoryFile-v0.1.68-linux-aarch64.tar.gz`（由 CI 交叉构建） |
| macOS arm64 / x86_64 | `DirectoryFile-v0.1.68-macos-arm64.dmg` / `.tar.gz`、`DirectoryFile-v0.1.68-macos-x86_64.dmg` / `.tar.gz`（含 `DirectoryFile.app`） |
| 跨平台源码 | `DirectoryFile-src-v0.1.68.zip`（同一份源码可构建全部平台，含 Rust 图标与 Linux 打包工具） |

其中 `.deb` 安装后的可执行文件为 `/usr/bin/directoryfile`，图标为 `/usr/share/icons/hicolor/256x256/apps/directoryfile.png`；`.tar.gz` 解压后直接运行 `DirectoryFile`；macOS `.dmg` 拖入「应用程序」即可。信创平台（麒麟 / UOS / openEuler，含 loongarch64 龙芯）可在目标架构用上面的源码与 `tools/package_linux.rs` 生成对应架构的 `.deb` / RPM。
配置文件位于 `~/.config/DirectoryFile`（若设置了 `XDG_CONFIG_HOME` 则随其变化）。
Linux / macOS 版不提供 Windows 自动更新，请通过发行包或手动替换二进制升级。

### 默认文件管理器 / Shell 集成（安全可控）

「工具 → 默认文件管理器 / Shell 集成…」提供三个独立开关：Win+E / 任务栏图标、双击普通文件夹、
右键菜单新增「用 Directory File 打开」。启用替换后自动提供「用 Windows 资源管理器打开」右键逃生口，
双击文件夹复用已有窗口，Shell 命名空间参数（`::{...}`、`shell:`、`/select,` 等）原样交还 Explorer。

只写当前用户的 `HKCU\Software\Classes`，不碰 `HKLM`、`Winlogon\Shell` 与 `Directory\shell` 默认动词；
写入前保存逐值原始快照（含 `DelegateExecute` 是否存在），「恢复 Windows 默认」精确还原；
目标键被其他程序占用时拒绝覆盖。由于「打开文件所在位置」与双击文件夹共用 `Folder\shell\open` 动词，
本程序的「在系统文件管理器中显示」在后台临时精确撤销该接管再调用 Shell 定位，避免与 Explorer 相互等待；
第三方程序的文件定位仍可能打开本程序窗口，关闭「双击普通文件夹」开关即可彻底避免。
命令行支持 `--set-default` / `--restore-default`。
程序启动时仍会自动清掉旧版遗留的那几项 `HKCU` 覆盖项，只删仍带旧版写入值的键。

不带文件夹参数时，程序分别读取 `%APPDATA%\DirectoryFile\last_dir_left.txt` 与
`last_dir_right.txt`，让左右窗格各自回到上次停留的位置；某个文件不存在、指向的盘符/目录
已失效时，对应窗格会打开系统的「下载」文件夹。从旧版升级时仍会读原来的 `last_dir.txt`，
直到该窗格导航到新目录为止。想清空记忆，删掉这两个文件即可。

## 主题 Themes

| 主题 | 说明 |
|---|---|
| **苹果现代 / macOS Sequoia light** | 默认主题。清爽的浅色配色，层次分明、文字清晰 |
| **Win11 云母 / Windows 11 Mica** | Windows 11 风格的浅色云母质感 |
| 明亮青绿 / Bright light | 明亮青绿 + 近白通透底，工具栏与侧栏半透明；文件列表保持近不透明确保清晰 |
| 现代暖灰 / Warm | 暖灰色系 |
| 暗夜 / Dark | 深色 |
| 跟随系统 / 按时间切换 | 读 Windows 的深浅色，或 19:00–07:00 自动变暗 |

> 命令行仍接受 `--theme cool`、`--theme opus` 作为「明亮青绿」的旧别名。

## 说明 Notes

* 这是一个**原创程序**：借鉴的是行为，不是任何其它程序的代码、图标或名字。
* 来源项目：[MultiTool Office Next](https://github.com/d8349565/MultiTool-Office-Next.git)（原作者 Lee），Apache-2.0。
  详见 [NOTICE](MULTITOOL-NOTICE.txt) 与 [LICENSE](LICENSE)。
* 开发过程中的取舍与实现细节都记在 [MECHANICS.md](MECHANICS.md) 里——从剪贴板的
  OLE 数据对象到回收站 `$I` 文件的解析，都写了为什么这么做。

---

<div align="center">

## English

**Directory File** (code name **FilePilot**) is a cross-platform two-pane file
manager for Windows, Linux (including Kylin / UOS / openEuler and domestic
CPUs) and macOS, written in Rust with eframe/egui 0.31. Folder tree on the left, a
column of commands in the middle, file list on the right.

It does the everyday things well and needs no extra tools installed: archives
(zip/tar/tar.gz) are unpacked in-process, EPUB/DOCX/PDF/CBZ can be read, files
can be renamed in place with a batch mode, pictures and audio can be previewed,
and the clipboard talks to Explorer in both directions. Deleted files go to the
Recycle Bin and can be put back — press **Ctrl+Z** to undo the last delete
without opening the bin.

An **Auto update** button on the right of the menu bar checks both GitHub and
Gitee for the latest release, downloads `DirectoryFile.exe`, verifies its
SHA-256 and lets a small helper swap it in after the window closes (asking for
administrator rights through UAC when the program sits in Program Files).

Five colour themes (macOS Sequoia light, Windows 11 Mica, bright translucent
teal, modern warm grey, dark) plus two automatic ones. On start-up it restores the last
visited folder for **each pane** (stored separately in
`%APPDATA%\DirectoryFile\last_dir_left.txt` and `last_dir_right.txt`); if one
drive or folder is gone, that pane opens Downloads instead of the user profile.
The navigation tree starts with a **Quick access** node above This PC, the
same place Explorer puts it. On start-up it reads the **four** most recently
visited folders from `%APPDATA%\DirectoryFile\recent_dirs.txt` and keeps that
list fixed for the whole session — it does not reshuffle as you navigate;
the next launch picks up the latest four again. Each entry shows only the
folder name (no expand arrow, no parent path), and a click opens it in the
file pane without scrolling the tree to its physical location. Below it, a
persistent **Bookmarks** node (Ctrl+B to add/remove) and per-pane status bars
showing the drive's free space are inspired by Oxide Explorer.

Inspired by Double Commander, `F4` opens a small built-in text editor,
ZIP/TAR.GZ archives can be browsed like folders (F5 or Ctrl+C/Ctrl+V extracts
selected entries), custom external-tool buttons can be added to the toolbar,
and an operations log records file actions. 18 common shortcuts can be rebound
or disabled in Tools → Customize shortcuts..., with an optional Vim
h/j/k/l navigation mode. Tools → System directory visibility... provides
checkboxes for navigation-tree places (Desktop, Documents, Downloads, Pictures,
Music, Videos, drives, Recycle Bin, Network) and OS directories (Windows,
Program Files, $Recycle.Bin, Unix system folders, plus custom absolute paths):
checking a directory shows all of its subdirectories, unchecking hides the
whole subtree, and the choice is saved in `system_dirs.txt`.

Since v0.1.62 the same source builds on **Windows, Linux (Kylin / UOS /
openEuler, UKUI / DDE / GNOME / KDE) and macOS**, for x86_64 (Zhaoxin /
Hygon), aarch64 (Kunpeng / Feiteng) and loongarch64 (Loongson). On Unix the
Recycle Bin uses the FreeDesktop Trash spec (`~/.local/share/Trash`) or
`~/.Trash` on macOS; clipboard file exchange uses `text/uri-list`, "Open with"
uses `xdg-mime` + `.desktop`, and terminals / elevation / native pickers use
the desktop's own tools. Settings live in `%APPDATA%\DirectoryFile` on Windows
and `$XDG_CONFIG_HOME/DirectoryFile` (default `~/.config/DirectoryFile`) on
Linux and macOS. Windows-only features (WinHTTP auto-update, Win+E and
Explorer shell replacement, UAC, IME subclassing) degrade cleanly. Run
`rustc --edition 2021 -O tools/package_linux.rs -o package_linux && ./package_linux` on the target architecture to generate a
`.desktop` launcher, a `.deb` package and an RPM spec.

This is an original program: its *behaviour* was studied, not anybody else's
code, logos or names.

Build with `cargo build --release`, test with `cargo test`.

Derived from [MultiTool Office Next](https://github.com/d8349565/MultiTool-Office-Next.git)
by Lee, Apache-2.0 — see [NOTICE](MULTITOOL-NOTICE.txt) and [LICENSE](LICENSE).

</div>
