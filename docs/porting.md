# Keydex 1.0.0 移植与验证

Keydex 以 [Neru 7e4ad347a](https://github.com/y3owk1n/neru/tree/7e4ad347a92d4d03b67461b8969f0da54a19c4ec) 的 Linux 桌面导航为起点。上游版权与 MIT 许可保留在 [LICENSE-NERU](../LICENSE-NERU)。使用方法见 [README](../README.md)，版本变化见[更新记录](../CHANGELOG.md)。

## 实现范围

**和 Go 原版逐项比对的部分**只有标签生成与二分定位。`tests/fixtures/neru.txt` 保存 44 组标签和 14 条二分按键序列。Rust 单元测试重放这些输入，检查顺序与最终坐标。其他功能主要用 Rust 测试和隔离桌面上的应用行为验证。

| 部分 | Keydex 1.0.0 的行为与边界 |
| --- | --- |
| 标签、网格与二分 | 支持普通和反向标签、前缀筛选、二分和四分、回退与重置。标签使用 ASCII 字母，未移植双手交替算法。普通网格为 9 × 9 加一次 3 × 3 细分，递归网格可多次细分 |
| 控件与搜索 | 从前台窗口 AT-SPI 树读取名称、角色和区域，也能用本地截图做轮廓识别或 OCR。支持文字、拼音、首字母、角色筛选、连续选择和空闲刷新。多音字、无名称控件和自绘界面可能误匹配或漏检 |
| 显示器与坐标 | 通过 Hyprland 或 Sway 读取显示器布局，处理缩放、旋转和负坐标。普通导航覆盖当前输出，显示器选择会给所有输出加标签。导入和导出使用全局逻辑坐标 |
| [鼠标与滚动](pointer.md) | 通过 layer-shell 抓取覆盖层输入，使用虚拟指针发送点击、拖动、框选及滚轮事件。组合点击需要虚拟键盘协议。Sway 上单点移动直接定位，平滑拖动在两种桌面均可用 |
| [Vim 文字模式](vim.md) | 在 OCR 快照上移动、搜索、按词跳转、按字符或行选取、块选复制和录制移动。字形位置由词框估算。编辑必须显式启用并通过可编辑文本验证，应用的按键行为会影响结果。没有完整的 Vim 命令语言 |
| 配置与自定义模式 | 支持 TOML 全局设置、窗口配置、主题、识别参数和键位。程序启动使用参数数组。配置字段、动作名称和快捷键以 Keydex 示例为准，不能直接沿用完整 Neru 配置 |
| [服务与宏](daemon.md) | 可独立运行，也能用同一用户的 Unix 套接字控制服务。服务一次管理一个任务，支持状态、事件、重载和顺序宏。服务宏串联模式，Vim 录制只重放本次会话中的移动 |

当前维护 Linux Wayland 上的 Hyprland 和 Sway。没有原生 X11、macOS、Windows 后端，也没有复刻 Neru 的整套 IPC 接口与窗口管理命令。OCR、轮廓检测和标签排布没有逐像素对照上游。

## 验证

在源码根目录运行。基础检查、后台服务测试和安装回退测试无需向当前桌面发送输入。

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
tests/daemon-smoke.sh target/release/keydex
./scripts/package.sh
tests/install-smoke.sh "dist/keydex-1.0.0-linux-$(uname -m).tar.gz"
```

服务测试用临时运行目录和模拟显示器检查 IPC、宏校验、无效重载、连接断开、信号退出和子进程清理。打包脚本在 `dist/` 生成本机架构的二进制包、源码包及 SHA-256 清单。安装测试在临时 HOME 中验证安装、保留用户配置、升级与程序回退。

### 隔离桌面测试

脚本使用临时 HOME、独立的无头 Sway 和 D-Bus 会话。按 Arch Linux 的路径编写，需要 `sway`、`wtype`、`python`、`python-gobject`、`gtk4`、`dbus`、`at-spi2-core`、`grim` 和 `wl-clipboard`。真实英文 OCR 检查还需 Tesseract 和 `eng` 语言包。如使用个人语言目录，在运行脚本前设置 `export TESSDATA_PREFIX="$HOME/.local/share/keydex/tessdata"`。

```sh
tests/wayland-smoke.sh target/release/keydex
tests/pointer-smoke.sh target/release/keydex
tests/modes-smoke.sh target/release/keydex
tests/wayland-vim.sh target/release/keydex
```

| 脚本 | 检查内容 |
| --- | --- |
| `wayland-smoke.sh` | 四种定位模式、真实 AT-SPI 控件、拼音搜索、连续选取、刷新、预览及五种基础鼠标动作。检查 GTK 收到的按键、连击次数和修饰键状态 |
| `pointer-smoke.sh` | 三击、带修饰键点击、三种鼠标键拖动、框选、中途取消和滚轮位移 |
| `modes-smoke.sh` | 长按滚动、自定义命令和预览、Vim 选区、剪贴板和双显示器移动。具备依赖时还运行真实英文 OCR |
| `wayland-vim.sh` | 用固定 OCR 数据和真实 GTK 文本框验证改写、删除、粘贴、撤销和重做。检查不可编辑目标与已变化文本会被拒绝 |

### Hyprland 快捷键测试

装有支持 Lua 的 Hyprland、labwc、wtype、D-Bus 和 Python 时，运行 `tests/hyprland-smoke.sh target/release/keydex` 可在独立的嵌套会话中加载 13 组示例绑定，验证网格、拖动、框选和自定义模式的启动与退出。脚本默认使用 `/dev/dri/renderD128`，也可通过 `WLR_RENDER_DRM_DEVICE` 指定可访问的渲染设备。脚本在临时会话中启用按键符号匹配以适配 wtype 的虚拟键盘布局。

## 重新录制 Go 对照样例

本次采用 [Rust Anything](https://github.com/erkamyaman/rust-anything) 的逐项录制、重放和比对思路，直接调用 Neru 内部 Go 包生成固定样例。没有使用自动翻译工具。普通 Rust 构建及测试都不依赖 Go 或上游仓库。

在 Keydex 根目录运行以下命令，需要 Go 1.27.5 和 Git。录制器放进临时仓库，以便访问 Go 的 internal 包。先比对差异，再决定是否更新预期结果。

```sh
upstream=$(mktemp -d)
git -C "$upstream" init -q
git -C "$upstream" fetch --depth=1 https://github.com/y3owk1n/neru.git 7e4ad347a92d4d03b67461b8969f0da54a19c4ec
git -C "$upstream" checkout --detach FETCH_HEAD
cp tests/fixtures/record.go "$upstream/keydex_record.go"
(cd "$upstream" && go run keydex_record.go) > "$upstream/neru.txt"
diff -u tests/fixtures/neru.txt "$upstream/neru.txt"
```
