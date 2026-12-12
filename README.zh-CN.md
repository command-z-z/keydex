<div align="center">

# Keydex

**用键盘点击按钮、拖动窗口内容、选取屏幕文字。**

[![Stable release](https://img.shields.io/badge/release-v2.0.0-23516d?style=flat-square)](https://github.com/command-z-z/keydex/releases/tag/v2.0.0)
[![Arch Linux](https://img.shields.io/badge/AUR-keydex--wayland--bin-1793d1?style=flat-square)](https://aur.archlinux.org/packages/keydex-wayland-bin)
[![License](https://img.shields.io/badge/license-MIT-237759?style=flat-square)](LICENSE)

[English](README.md) · 简体中文 · [安装](#安装) · [快捷键](#快捷键) · [操作手册](docs/usage.md)

</div>

Keydex 是用 Rust 写的 Wayland 键盘导航工具，支持 **Hyprland 和 Sway**。在任意应用中按下 <kbd>Super</kbd> + <kbd>I</kbd>，松开后输入目标旁的字母，就能点击它。

![Keydex Hints 为计算器的二十个按钮分配字母标签，数字 7 标为 G，数字 4 标为 KS](docs/hints.png)

图中按 `g` 就能点 **7**，依次按 `k`、`s` 就能点 **4**。不用按 Shift。想先确认位置，用 <kbd>Super</kbd> + <kbd>.</kbd> 打开精调，输入标签后用方向键移动准星，按 Enter 点击。

## 五种模式

**Hints 标签**优先读取前台窗口的无障碍控件。按 `/` 输入名称、拼音或首字母，例如用 `sz` 找到“设置”。自绘界面可以结合本地 OCR 和图标轮廓定位。画布里没有标签时，下面三种网格与分区方式仍可使用。

| Grid · 网格 | Recursive Grid · 递归网格 |
| :---: | :---: |
| [![网格内每格都有行列字母，右下方的 Save 在 JK 格内](docs/grid.png)](docs/grid.png) | [![递归网格把当前区域划分成九格](docs/recursive-grid.png)](docs/recursive-grid.png) |
| 按 `j k` 选中图中 Save 所在的大格，再按 `k` 选下方中间的小格。 | 按 `r t y`、`f g h`、`v b n` 对应的键逐层缩小范围。 |
| **Bisect · 二分定位** | **Vim · 屏幕文字** |
| [![二分定位的准星落在 Save 按钮上](docs/bisect.png)](docs/bisect.png) | [![Vim 选中了笔记中的一行文字](docs/vim.png)](docs/vim.png) |
| `h j k l` 保留左、下、上、右半区，`y u b n` 选择四角。按 Enter 确认。 | 按 `/` 搜索，`v` 开始选择，`hjkl` 移动，`y` 复制。 |

## 安装

当前稳定版为 **[v2.0.0](CHANGELOG.md)**。预编译包面向 Linux x86_64，需 glibc 2.39 或更新版本。桌面需提供 `hyprctl` 或 `swaymsg`、layer-shell 和虚拟指针协议。

### Arch Linux · AUR

使用 [`keydex-wayland-bin`](https://aur.archlinux.org/packages/keydex-wayland-bin) 安装预编译版。`keydex-bin` 是另一款密码管理器，两者都使用 `keydex` 命令。已有该程序时请先核对包名和冲突提示。

```sh
paru -S keydex-wayland-bin
```

也可以用 `yay -S keydex-wayland-bin`。已安装 `git` 和 `base-devel` 的用户也可以直接从 AUR 获取配方。新包暂时搜不到时，可以用这个方法。

```sh
git clone https://aur.archlinux.org/keydex-wayland-bin.git &&
cd keydex-wayland-bin &&
makepkg -si
```

AUR 将程序安装到 `/usr/bin/keydex`。首次安装可用 `keydex config init` 生成带阅读模式和中英文识别设置的配置。已有配置时跳过第一条命令，程序会拒绝覆盖。

```sh
keydex config init
keydex config check
```

<details>
<summary>下载 GitHub 安装包或从源码构建</summary>

从 [GitHub Releases](https://github.com/command-z-z/keydex/releases/tag/v2.0.0) 下载二进制包和校验文件。在同一空目录中执行以下命令。

```sh
base=https://github.com/command-z-z/keydex/releases/download/v2.0.0
curl -fLO "$base/keydex-2.0.0-linux-x86_64.tar.gz" &&
curl -fLO "$base/SHA256SUMS" &&
sha256sum --check --ignore-missing SHA256SUMS &&
tar -xzf keydex-2.0.0-linux-x86_64.tar.gz &&
cd keydex-2.0.0 &&
./install.sh
```

安装脚本使用 `~/.local/bin/keydex`，请确保该目录在 PATH 中。首次安装会写入示例配置，升级保留已有配置。要回退程序，在解压目录执行 `./install.sh --rollback`，再恢复与旧版匹配的配置。已启用服务时需重启。

从源码构建需要 Rust 1.92+、Cargo、pkg-config、C 编译工具链，以及 Cairo、libxkbcommon、AT-SPI 和 GLib 开发库。打包脚本另需 Python 3。

```sh
git clone --branch v2.0.0 https://github.com/command-z-z/keydex.git
cd keydex
cargo build --release --locked
./target/release/keydex doctor
```

</details>

**可选依赖**按需安装。网格、递归网格和二分定位都可以独立使用。

| 功能 | Arch Linux 软件包 |
| --- | --- |
| 轮廓识别与截图 | `grim` |
| 中英文 OCR 与 Vim 文字识别 | `grim`、`tesseract`、`tesseract-data-chi_sim`、`tesseract-data-eng` |
| Vim 复制与粘贴 | `wl-clipboard` |
| 编辑应用内文字 | `wtype`，应用需提供可编辑的 AT-SPI 文本接口 |

## 第一次使用

在图形会话的终端中运行以下命令。

```sh
keydex doctor
keydex grid --dry-run
```

依次按 `a a g`，终端会打印目标坐标，不会点击。按 Esc 取消。接着把需要的快捷键加进桌面配置，安装程序不会改动你的按键。

- **Hyprland** 使用 Lua 配置时，从 [hyprland.lua](examples/hyprland.lua) 复制需要的绑定。AUR 用户请用 `/usr/share/doc/keydex/examples/hyprland.lua`，其中已设置 `/usr/bin/keydex`。保存后运行 `hyprctl reload` 和 `hyprctl configerrors`。
- **Sway** 在配置中加入 `bindsym Mod4+i exec keydex toggle hints`，然后运行 `swaymsg reload`。其他快捷键也可按下表设置。注意检查已有绑定。
- **可选常驻服务**使同一快捷键可关闭当前模式，另一组快捷键可直接切换。AUR 已提供用户服务，在图形会话中运行 `systemctl --user enable --now keydex.service`。若提示缺少会话变量或使用手动安装版，见[服务配置](docs/daemon.md)。

从手动安装切换到 AUR 时，用 `type -a keydex` 和 `systemctl --user cat keydex.service` 核对实际路径。用户目录中的程序和服务文件可能仍会优先加载。

## 快捷键

下表与 [Hyprland 示例](examples/hyprland.lua) 一一对应。`Super` 通常是 Windows 键，已将 Caps Lock 映射到 Super 的用户也可以按 Caps Lock。示例用 `keydex toggle …` 启动，下表列出可直接执行的命令。

| 快捷键 | 用途 | 独立命令 |
| --- | --- | --- |
| `Super+I` | 输入标签点击 | `keydex hints` |
| `Super+.` | 选标签，方向键微调，Enter 确认 | `keydex hints --precise` |
| `Super+/` | 搜索名称、拼音或首字母 | `keydex hints --search` |
| `Super+Ctrl+/` | 同时定位文字和图标，确认后点击 | `keydex hints --strategy segment --precise` |
| `Super+Shift+S` | 连续选择，Esc 退出 | `keydex hints --repeat` |
| `Super+Shift+I` | 网格 | `keydex grid` |
| `Super+Alt+I` | 递归网格 | `keydex recursive_grid` |
| `Super+Ctrl+I` | 二分定位 | `keydex bisect` |
| `Super+Shift+D` | 依次选择起点和终点，拖动 | `keydex grid --action drag` |
| `Super+Shift+B` | 选择矩形对角，框选 | `keydex grid --action box_select` |
| `Super+O` | 在指针处滚动，`j/k` 下移或上移 | `keydex scroll` |
| `Super+Shift+V` | 选择与复制文字 | `keydex vim` |
| `Super+Alt+V` | 编辑一次 | `keydex vim --edit` |
| `Super+Ctrl+V` | 连续编辑，完成后重读 | `keydex vim --edit --repeat` |
| `Super+P` | 选显示器，指针移到该屏中心 | `keydex monitor` |
| `Super+Shift+R` | 使用示例中的 `[modes.read]` | `keydex mode read` |

### 怎么右击、双击或只移动鼠标？

假设标签是 `AS`。在普通定位下，直接输入 `as` 是左击。**选中目标时按住** Shift 右击、Ctrl 中击、Alt 双击、空格只移动。精调模式下，在最后按 Enter 时按住对应键。松开修饰键前可按 Esc 取消。

要向应用发送 **Ctrl + 左键**，先轻按 F2，再输入标签。F3 和 F4 分别预选 Shift + 左键、Alt + 左键。再按同一个功能键取消预选。详见[鼠标与网格](docs/pointer.md)。

### 怎么复制或修改文字？

在 Vim 模式按 `/` 搜索，Enter 跳转，`yiw` 复制当前词，`yy` 复制整行。按 Ctrl + L 重读，Ctrl + D 或 Ctrl + U 滚动后重读。OCR 识别屏幕可见内容，结果可能有误。

**编辑默认关闭**。用 `keydex vim --edit --dry-run` 练习。`ciw` 改写当前词，`:s/cat/dog/g` 预览当前行的字面替换，Enter 提交。`x` 和 `dd` 会直接删除。无法核对焦点、文字或选区时会停止写入，光标或选区仍可能变化。详见 [Vim 手册](docs/vim.md)。

## 配置与文档

以下选项均可按需启用，原有快捷键保持不变。

- `keydex hints --alternate-hands` 在一个多字母标签内按 QWERTY 键位交替使用左右手。要长期启用，在 `[hints]` 下设置 `alternate_hands = true`，左右手各至少选两个不同字母。
- `keydex grid --no-subgrid --precise` 输入行列后直接微调，按 Enter 点击。去掉 `--precise` 就会在第二个字母按下时点击大格中心。要默认跳过细分，在 `[grid]` 下设置 `subgrid = false`。
- 将 `[recursive_grid]` 下的 `keys` 替换为 `levels = [["qw", "as"], ["rty", "fgh", "vbn"]]`，先分成四格，再分成九格。最后一种布局会重复使用，按 Backspace 退回上一级。

[配置示例](examples/keydex.toml) 默认使用 `chi_sim+eng`。没有配置文件时，默认语言为 `eng`。用 `keydex config path` 查看配置位置，修改后运行 `keydex config check`。常驻服务运行时再执行 `keydex reload`。请使用本人拥有的普通文件，大小不超过 1 MiB，组和其他用户不可写。

- [操作与命令参考](docs/usage.md) · [常驻服务、宏与事件](docs/daemon.md) · [更新记录](CHANGELOG.md)
- [移植范围与测试](docs/porting.md) · [搜索基准](docs/performance.md) · [提交问题](https://github.com/command-z-z/keydex/issues)

Keydex 以 [Neru](https://github.com/y3owk1n/neru) 的桌面导航功能为起点，使用 Rust 实现，运行时无需安装 Neru 或 Go。项目采用 [MIT 许可证](LICENSE)，保留 [Neru 的版权声明](LICENSE-NERU)。
