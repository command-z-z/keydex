# Keydex 2.0.0

2026-12-12 · Linux Wayland · Stable

Keydex 2.0.0 brings keyboard navigation, fine pointer control and opt-in Vim editing to Hyprland and Sway.

## Try it

- Press **Super + I** with the [example bindings](https://github.com/command-z-z/keydex/blob/v2.0.0/examples/hyprland.lua) and type a label. Use **Super + .** to adjust with the arrow keys before clicking.
- Try `keydex grid --no-subgrid --dry-run` and type `a a` to print the center of the first cell without clicking. Use `keydex hints --alternate-hands` for QWERTY labels that alternate hands.
- Search for `sz` to find 设置. Chinese OCR now targets matching characters within a longer label. Single boxes containing several characters use estimated widths.
- Configure a different layout at each depth of the recursive grid. All 16 example shortcuts and the default 3×3 layout are unchanged from RC1.

## Reliability and upgrades

- Vim editing checks the focused field and selection again before sending text. Editing stays off by default. Avoid changing focus while typing is in progress.
- The daemon can process cancellation while other clients are still sending requests. It also cleans up helpers left behind by crashed workers.
- Run `keydex config init` on a fresh installation. It will never overwrite an existing file. Configurations must be regular files owned by you, at most 1 MiB, without group or other write access.
- On upgrade, run `keydex config check` and restart the user service if enabled with `systemctl --user restart keydex.service`.

[Installation and shortcuts](https://github.com/command-z-z/keydex/blob/v2.0.0/README.md) · [中文说明](https://github.com/command-z-z/keydex/blob/v2.0.0/README.zh-CN.md) · [Arch Linux AUR](https://aur.archlinux.org/packages/keydex-wayland-bin)

## 中文摘要

正式版新增双手交替标签、两键选格和逐层递归网格。中文 OCR 搜索会尽量定位匹配的字。修复了同一窗口切换输入框时可能误写、后台请求阻塞及异常退出后识别进程残留的问题。升级后原有快捷键仍然可用，运行 `keydex config check` 检查配置，已启用常驻服务的用户请重启服务。

# Keydex 2.0.0-rc.1

2026-12-12 · Linux Wayland 候选版本

保留 1.0.0 的 13 组示例快捷键。新增 **Super + .** 微调定位、**Super + Ctrl + /** 同时查找文字与图标、**Super + Ctrl + V** 连续编辑。

- **定位**支持选点后用方向键微调，Tab 吸附，Enter 确认。F2、F3、F4 可预选组合点击。网格尺寸和键位可配置。
- **搜索**先匹配本次检测到的全部可见目标，再显示前 512 项，保留同位置别名和手动选择。修复相邻英文按钮被合并、角色过滤返回网格点的问题。
- **视觉识别**新增 `segment`、截取范围和 OCR 置信度设置。视觉识别和 Vim 默认优先截取前台窗口所在区域。要沿用整屏识别，可加 `--capture-scope screen`。
- **文字模式**支持字符查找、单行字面替换、命名寄存器、滚动重读、连续编辑和重复修改。替换与删除会核对应用选区，整行删除还需核对行边界。修复了拼音搜索定位偏移、复制指令误删字符和操作计数不一致。普通 Vim 仍默认关闭编辑。
- **服务**支持用同一快捷键关闭当前模式，另一组快捷键直接切换。支持并行查询、事件筛选、事件命令与最近错误记录。切换会取消未完成的宏步骤。

升级时合并所需的[配置](examples/keydex.toml)与[快捷键](examples/hyprland.lua)，运行 `keydex config check`，重启已启用的用户服务。回退程序时也请恢复旧版配置。详见[移植范围](docs/porting.md)和[命令行基准](docs/performance.md)。

# Keydex 1.0.0

2026-12-12 · Linux Wayland

本次发布从 0.2.0 升级。以下版本号对应开发路线中的里程碑，本次提供一个 1.0.0 安装包。

| 里程碑 | 交付范围 |
| --- | --- |
| 0.3 | 控件名称、文字和拼音首字母搜索，筛选、连续选取、手动和空闲刷新 |
| 0.4 | 三击、修饰键点击、三种鼠标键拖动、框选和平滑移动 |
| 0.5 | Vim 搜索、标签跳转、块选和受控编辑 |
| 0.6 | TOML 全局设置、主题、按应用覆盖和平滑滚动 |
| 0.7 | 用户服务、本地 IPC、事件流、宏、配置重载 |
| 1.0 | 减少重复绘制和扫描，增加隔离桌面测试、安装、校验及回退 |

原有八个快捷键仍可使用。普通 Vim 模式默认只读。编辑需要显式传入 `--edit`，且应用需通过 AT-SPI 提供可验证的可编辑文本。拖动要连续选取两个位置。原来的 `Ctrl` 选码仍为中键，`--action ctrl_click` 才发送 Ctrl 加左键。

从二进制包安装时，在解压后的目录运行 `./install.sh`。已有配置不会被覆盖。可运行 `./install.sh --rollback` 恢复上次保存的程序。若启用了后台服务，安装或回退后需重启该服务。旧版可能无法解析新版配置，请保留原配置备份。
