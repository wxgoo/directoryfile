# Shift+Delete 仍不生效 —— 给助手的代码与实测资料

> 仓库：`wxgoo/directoryfile`（GitHub / Gitee），Rust + eframe/egui 0.31 + winit 0.30.13，Windows x64。
> 分支 `main`，最新 tag `v0.1.18`（已发布，含最终修复）。构建：`cargo +stable-x86_64-pc-windows-msvc build --release`

---

## ⚠️ 更新：真正的根因已找到（请优先看这一节）

**不是位语义，是 egui-winit 把整个 `Shift+Delete` 吞掉了。**

`egui-winit-0.31.1/src/lib.rs:1044`：

```rust
fn is_cut_command(modifiers: egui::Modifiers, keycode: egui::Key) -> bool {
    keycode == egui::Key::Cut
        || (modifiers.command && keycode == egui::Key::X)
        || (cfg!(target_os = "windows") && modifiers.shift && keycode == egui::Key::Delete)
}
```

`egui-winit-0.31.1/src/lib.rs:765` `on_keyboard_input`：

```rust
if pressed {
    if is_cut_command(self.egui_input.modifiers, active_key) {
        self.egui_input.events.push(egui::Event::Cut);
        return;                     // ← 直接返回，不再 push Event::Key
    }
    // ...
}
self.egui_input.events.push(egui::Event::Key { ... });
```

**Windows 上按住 Shift 按 Delete，egui-winit 只发 `Event::Cut` 并 `return`，
根本不产生 `Event::Key { key: Delete, pressed: true }`。** 应用原来的
`keyboard()` 只过滤 `Event::Key { pressed: true }`，于是 `pressed` 为空 →
`if pressed.is_empty() { return; }` → 什么都没发生。

之前所有关于 `GetKeyState` 低位 / 高位 / 线程时序的修复，都作用在**一个根本不存在
的 Delete 事件**上，所以「Shift+Del 没反应」始终没修好；而「任何键+Del 都永久删除」
是独立的粘滞位 bug，已由 0x8000 修正解决。

**这也解释了早期探针里那个被误判为「注入工具问题」的现象**：日志里只有
`Key(Delete, down=false, mod=Modifiers { shift: true })`（只有抬起、没有按下），
并伴随一个「伪 Cut 事件」——那个 Cut 就是 Shift+Delete 本身。

### 修复（v0.1.18，`src/app.rs::App::keyboard()`）

1. 收集事件时同时记录 `egui::Event::Cut`；早退条件改为
   `if pressed.is_empty() && !cut { return; }`。
2. 诊断日志加 `cut=` 字段。
3. `cut_is_shift_delete = cut && wants_permanent_delete(default, live, win)`
   ——`Event::Cut` 也是 Ctrl+X 的产物，所以用修饰键区分；
   `i.modifiers` 是 egui-winit 用来做这个决定的同一份状态，且跨帧持久
   （`self.egui_input.modifiers` → `take_egui_input` 的 `RawInput.modifiers`）。
4. 主路径：`cut_is_shift_delete && !typing` → `Action::DeletePermanent`。
   编辑态下 `Event::Cut` 留给 TextEdit（Windows 文本框里 Shift+Del 就是剪切）。
5. 内联改名分支同样识别 Cut，取消改名后按永久/普通删除处理。

### 为什么注入探针永远测不出来

`keybd_event` / `SendInput` 实测：

```
Shift 按下后:   GetKeyState=0xFF80  GetAsyncKeyState=0x8001   ← Shift 确实按住
Delete 按下后:  GetKeyState=0x0000  GetAsyncKeyState=0x0000   ← 合成 Shift 被系统清掉
```

Windows 在注入下一个键时会释放**合成的**修饰键（物理键盘没有 Shift 按下），
所以自动注入无法复现真人 Shift+Del。**不要用 SendInput 结果作为「bug 存在」的证据**。

### 闭环验证

- 源码链：winit `get_agnostic_mods()` → `key_pressed()` = `GetKeyState & (1<<15)`
  → `ModifiersChanged` → egui-winit 持久 `egui_input.modifiers` →
  `is_cut_command` → `Event::Cut` → 我们的 `keyboard()`。
- 单测 `cut_event_from_egui_winit_deletes_for_good`：喂 `Event::Cut` +
  `i.modifiers.shift=true`，断言产出 `DeletePermanent`。
- 单测 `ctrl_x_cut_event_does_not_delete_for_good`：Ctrl+X 的 Cut 不得触发删除。
- 单测 `live_modifiers_cover_a_shift_pressed_in_a_previous_frame`（P2 建议）。
- 全量 256 项测试通过。

### 关于助手的 P1 建议

「把 `permanent` 计算挪进 `K::Delete` 分支让 `live_mods` 跨帧生效」——
**实测是等价的、无需改动**：`egui-winit` 的 `self.egui_input.modifiers` 本来就是
跨帧持久字段，`take_egui_input` 每帧把它填进 `RawInput.modifiers`，
`ctx.input(|i| i.modifiers)` 拿到的就是它。而且 `permanent` 已在循环外、
`live_mods` 之后计算，跨帧语义早已生效。所以 P1 是没有行为变化的代码搅动，跳过。

三路 OR 保留、`SetWindowsHookEx` / 窗口子类化均不采用（与助手结论一致）。

---

## 0. 先纠正一个前提：`DeletePermanent` 的执行器不在 `ops.rs`

`ops.rs` 里**没有** `DeletePermanent` 这个名字。删除只有一个入口，permanent 是个 `bool`：

```
src/ui.rs:185    DeleteDialog(Vec<PathBuf>),
src/ui.rs:187    DeletePermanent(Vec<PathBuf>),      // Action 枚举

src/app.rs:1650  Action::DeleteDialog(items)    => self.dialog = Some(Dialog::Delete { items, permanent: false })
src/app.rs:1666  Action::DeletePermanent(items) => self.dialog = Some(Dialog::Delete { items, permanent: true  })

src/app.rs:4026  Dialog::Delete { items, permanent } => ... self.job = Some(ops::start_delete(items, permanent))
src/ops.rs:308   pub fn start_delete(items: Vec<PathBuf>, permanent: bool) -> Job
src/trash.rs:28  pub fn delete_permanently(items) -> shell_delete(items, FOR_GOOD)   // 不带 FOF_ALLOWUNDO
src/trash.rs:12  pub fn send_to_recycle_bin(items) -> shell_delete(items, RECYCLE)  // 带 FOF_ALLOWUNDO
```

**两个 Action 都会弹确认框**（`Dialog::Delete`），区别只在 `permanent` 标志和确认框里的一句文案
（`src/app.rs:4055`：`"文件会被永久删除，不进回收站。"` / `"文件会移到回收站，可以还原。"`）。
所以「DeletePermanent 不弹框所以看起来没反应」这个假设可以排除。

---

## 1. 键盘分发 —— `src/app.rs:2282` `App::keyboard()`

```rust
fn keyboard(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
    if self.dialog.is_some() || self.tool.is_some() {
        return;                                  // ← 有模态框时整个键盘处理直接返回
    }
    let pressed: Vec<(egui::Key, egui::Modifiers)> = ctx.input(|i| {
        let mut v = Vec::new();
        for e in &i.events {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                v.push((*key, *modifiers));
            }
        }
        v
    });
    if pressed.is_empty() { return; }
    // …… 诊断日志（FILEPILOT_DIAG=1）……

    if self.panes[self.active].tab().renaming.is_some() {
        // 内联改名中：Esc 取消改名；Del 取消改名并删除（见下）
        // ……
        return;
    }

    let typing = self.text_field_has_focus(ctx) && !ctx.is_context_menu_open();
    let active = self.active;
    let ev_mods = ModifierKeys {
        shift: pressed.iter().any(|(_, m)| m.shift),
        ctrl:  pressed.iter().any(|(_, m)| m.command || m.ctrl),
        alt:   pressed.iter().any(|(_, m)| m.alt),
    };
    let live_mods = live_modifiers(ctx);
    let win_mods  = win_modifiers();
    let ctrl = ev_mods.ctrl || live_mods.ctrl || win_mods.ctrl;
    let alt  = ev_mods.alt  || live_mods.alt  || win_mods.alt;
    let shift = ev_mods.shift || live_mods.shift || win_mods.shift;
    let permanent = wants_permanent_delete(ev_mods, live_mods, win_mods);

    for (key, _) in pressed {
        use egui::Key as K;
        match key {
            // ……
            K::Delete if !typing && permanent => {
                actions.push(Action::DeletePermanent(Vec::new()));   // ← Shift+Del
            }
            K::Delete if !typing => actions.push(Action::DeleteDialog(Vec::new())),
            K::Delete if permanent => {
                // 在过滤框里打字时，Shift+Del 依然表示永久删除
                actions.push(Action::DeletePermanent(Vec::new()));
            }
            // ……
        }
    }
}
```

**注意**：`self.dialog.is_some() || self.tool.is_some()` 会在有对话框时让**所有**快捷键失效。
`Dialog::Delete` 自己会处理 Enter / Esc（`src/app.rs:4093` `delete_confirm_pressed`）。

---

## 2. 修饰键取法 —— `src/app.rs:640–800`

```rust
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct ModifierKeys { shift: bool, ctrl: bool, alt: bool }

/// 只有光秃秃的 Shift 才允许永久删除；Ctrl / Alt 一票否决。
fn wants_permanent_delete(ev: ModifierKeys, live: ModifierKeys, win: ModifierKeys) -> bool {
    let ctrl  = ev.ctrl  || live.ctrl  || win.ctrl;
    let alt   = ev.alt   || live.alt   || win.alt;
    let shift = ev.shift || live.shift || win.shift;
    shift && !ctrl && !alt
}

/// GetKeyState 与 GetAsyncKeyState 都只读高位 0x8000。
fn win_key_down(sync: u16, asynchronous: u16) -> bool {
    sync & 0x8000 != 0 || asynchronous & 0x8000 != 0
}

#[cfg(windows)]
fn win_modifiers() -> ModifierKeys {
    extern "system" {
        #[link(name = "user32")] fn GetKeyState(v_key: i32) -> i16;
        #[link(name = "user32")] fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    let down = |vk: i32| unsafe {
        win_key_down(GetKeyState(vk) as u16, GetAsyncKeyState(vk) as u16)
    };
    ModifierKeys {
        shift: down(VK_SHIFT),
        ctrl:  down(VK_CONTROL),
        alt:   down(VK_MENU),
    }
}

/// egui 的实时修饰键状态
fn live_modifiers(ctx: &egui::Context) -> ModifierKeys {
    ctx.input(|i| ModifierKeys {
        shift: i.modifiers.shift,
        ctrl:  i.modifiers.ctrl || i.modifiers.command,
        alt:   i.modifiers.alt,
    })
}
```

---

## 3. 删除执行器 —— `src/trash.rs` + `src/ops.rs`

### `src/trash.rs:42` `shell_delete()`

```rust
const FO_DELETE: u32 = 0x0003;
const FOF_SILENT: u16 = 0x0004;
const FOF_NOCONFIRMATION: u16 = 0x0010;
const FOF_ALLOWUNDO: u16 = 0x0040;      // ← 决定进不进回收站
const FOF_NOCONFIRMMKDIR: u16 = 0x0200;
const FOF_NOERRORUI: u16 = 0x0400;

let mut flags = FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOF_SILENT;
if kind == delete_kind::RECYCLE {
    flags |= FOF_ALLOWUNDO;              // ← 只有「进回收站」才带这个标志
}

let mut aborted: i32 = 0;
let op = SHFILEOPSTRUCTW { hwnd: null_mut(), wFunc: FO_DELETE, pFrom: list.as_ptr(), /* … */
                           fFlags: flags, fAnyOperationsAborted: &mut aborted, /* … */ };
let result = unsafe { SHFileOperationW(&op) };
if result == 0 && aborted == 0 {
    Vec::new()                            // 全部成功
} else {
    items.to_vec()                        // Shell 拒绝了 → 交给调用方兜底
}
```

路径在交给 Shell 前用 `crate::model::plain_path()` 去掉 `\\?\` 前缀（Shell 不认）。

### `src/ops.rs:308` `start_delete()`

```rust
pub fn start_delete(items: Vec<PathBuf>, permanent: bool) -> Job {
    // ……
    if permanent {
        // Shift+Delete 同样交给 Shell，但**不带** FOF_ALLOWUNDO
        let refused = crate::trash::delete_permanently(&items);
        ok += items.len() - refused.len();
        remaining = refused;
    } else {
        let refused = crate::trash::send_to_recycle_bin(&items);
        ok += items.len() - refused.len();
        remaining = refused;
    }
    for (n, src) in remaining.iter().enumerate() {
        // ……
        let r = if src.is_dir() { fs::remove_dir_all(src) } else { fs::remove_file(src) };
        match r {
            Ok(_) => ok += 1,
            Err(_) => {
                let _ = clear_readonly(src);      // 只读属性清掉再试一次
                let again = if src.is_dir() { fs::remove_dir_all(src) } else { fs::remove_file(src) };
                match again { Ok(_) => ok += 1, Err(e) => { failed.push((src.clone(), e.to_string())); } }
            }
        }
    }
    // 失败项进 failed，弹 toast 报错，不存在 let _ = 把错误吞掉的情况
}
```

**结论：ops / trash 这一层是正确的，没有 bug。** 永久删除走 `SHFileOperationW` 且不带 `FOF_ALLOWUNDO`，
返回值和 `fAnyOperationsAborted` 都检查，失败会被报告并回落到 `fs::remove_file`。

---

## 4. 实测数据（本机 Win32 探针，`tools/probe-*.ps1`，已随提交删除）

### 4.1 `GetKeyState` / `GetAsyncKeyState` 各位的真实语义

```
                        sync(GetKeyState)      async(GetAsyncKeyState)
按住 Shift              0xFF80                 0x8000
按住 Shift + 别的键      0xFF81                 0x8000
松开 Shift（即刻）        0x0000 / 0x0001       0x0000
松开 Shift 500ms 后      0x0001（残留！）        0x0000
按住 Ctrl 时读 SHIFT     0x0001（不变！）        0x0000
```

- **高位 0x8000 = 「此刻是否按下」**（两个 API 都是）。低位 0x0001 是「自上次调用以来按过」的粘滞位，
  松开后不消失，换成按 Ctrl / Alt 也不变。旧代码读的正是这个低位。
- `GetAsyncKeyState` 的高位实测**不会残留**，松手瞬间即归 0，可安全当作全局物理状态用。
- ⚠️ 旧代码用的是 `GetAsyncKeyState(...) & 0x0001` —— 按 MSDN，异步状态的**低位**是 toggle 位，
  会被别的进程下一次调用清掉，确实不可靠。

### 4.2 `GetKeyState` 是「按线程」的（重要）

`GetKeyState` 反映的是**本线程最后处理的那条输入消息**时的键盘状态。探针实测：

```
注入 Shift 按下 → 系统全局 GetKeyState = 0xFF80（其他线程也读得到）
但应用线程在处理 Delete 按下那一刻读到 shift = 0x0000
（因为 Shift 的按下消息还没被本线程取出来）
```

所以**只**用 `GetKeyState & 0x8000` 仍可能漏掉 Shift —— 这就是本轮额外叠加
`GetAsyncKeyState & 0x8000` 的原因。

### 4.3 应用诊断日志

设 `FILEPILOT_DIAG=1` 后，日志写到 `%TEMP%\directoryfile-diag.log`，每次按键一行：

```
key active=0 dialog=false tool=false rename=false focus=- \
  ev=ModifierKeys { shift: false, ctrl: false, alt: false } \
  live=ModifierKeys { shift: false, ctrl: false, alt: false } \
  win=ModifierKeys { shift: false, ctrl: false, alt: false } \
  raw=shift=0x0000/0x0000 ctrl=0x0001/0x0000 alt=0x0001/0x0000 permanent=false keys=["Delete"]
```

`raw` 字段格式是 `sync/async`。**手工按住 Shift 按一次 Del，把这一行发出来，就能定位到底哪一路失灵。**

---

## 5. 现在的状态 / 还没解决的问题

**已解决**：`0x0001` 粘滞位导致「任何键 + Del 都永久删除」。v0.1.17 已修并发布。

**仍未闭环**：**Shift+Del 的正向行为还没有拿到端到端的决定性证据。**

- 键盘注入探针（`SendInput`）在应用侧只看到 Delete 的**抬起**，看不到**按下**；
  应用日志里 `raw=shift=0x0000`，而同一时刻系统全局是 0xFF80。
  这更像是注入工具本身的问题（注入的按键没进到应用的窗口消息队列），
  但**不能排除**是程序侧收不到 Shift。
- 人工按键与注入按键的差别在于：人工按下 Shift 一定会先产生一条
  `WM_KEYDOWN(VK_SHIFT)` 并被应用线程取走，`GetKeyState` 的时序问题就不存在。

---

## 6. 请助手重点看的三个问题

1. **`GetKeyState` 的线程时序**：只读高位 0x8000 够不够？叠加 `GetAsyncKeyState` 高位是否引入
   误判风险（异步位会不会在别的程序调用后变脏）？两个 API 的「此刻按下」语义在
   Windows 文档里其实是反的（`GetKeyState` 高位=按下，`GetAsyncKeyState` 文档说低位=按下），
   我们以实测为准，这算不算走偏？
2. **egui 侧**：`i.modifiers.shift` 与按键事件自带的 `modifiers.shift`，在 winit 0.30.13
   的 Windows 实现下是不是同一份数据？winit 的 `get_agnostic_mods()` 用的是
   `GetKeyState(vkey) & (1 << 15)`（`platform_impl/windows/keyboard_layout.rs` 的 `key_pressed`），
   那它构造出来的事件修饰键应当是可靠的 —— 为什么之前实测 Delete 事件带的是 `shift: false`？
   那个观测是在 Shift **已经松开**之后采样的吗？
3. **架构层面**：现在「事件修饰键 / egui 实时状态 / Win32 物理状态」三路 OR，
   是不是不如直接用 winit 事件里的 `modifiers` 一路？如果 egui 侧本来就不该信，
   那正确的做法是不是应该改成在 `WM_KEYDOWN` 阶段自己拦（`SetWindowsHookEx` 或
   窗口子类化），而不是事后猜？

---

## 7. 复现步骤

```bash
cargo +stable-x86_64-pc-windows-msvc build --release
cargo +stable-x86_64-pc-windows-msvc test          # 253 项，应全绿
set FILEPILOT_DIAG=1 && target\release\DirectoryFile.exe <任意目录>
# 选中一个文件，按住 Shift 按 Del，看 %TEMP%\directoryfile-diag.log 里 "key active=" 那一行
```

新增的 6 个回归测试（`src/app.rs` 的 `mod pane_tests`）：

- `only_shift_alone_deletes_for_good`
- `ctrl_del_opens_the_delete_dialog_instead_of_deleting_for_good`
- `shift_del_deletes_for_good`
- `only_the_live_high_bit_counts_as_a_key_being_down`
- `the_async_state_covers_a_thread_that_has_not_seen_the_shift_yet`
- `the_windows_shift_flag_is_the_live_high_bit`
