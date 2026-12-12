# Keydex 2.0.0 移植与验证

Keydex 以 [Neru 7e4ad347a](https://github.com/y3owk1n/neru/tree/7e4ad347a92d4d03b67461b8969f0da54a19c4ec) 的 Linux 桌面导航为起点。上游版权与 MIT 许可保留在 [LICENSE-NERU](../LICENSE-NERU)。使用方法见 [中文使用指南](../README.zh-CN.md)，版本变化见[更新记录](../CHANGELOG.md)。

## 实现范围

**和 Go 原版逐项比对的部分**只有标签生成与二分定位。`tests/fixtures/neru.txt` 保存 44 组标签和 14 条二分按键序列。Rust 单元测试重放这些输入，检查顺序与最终坐标。其他功能主要用 Rust 测试和隔离桌面上的应用行为验证。

| 部分 | Keydex 2.0.0 的行为与边界 |
| --- | --- |
| 标签、网格与二分 | 支持普通和反向标签、前缀筛选、二分和四分、回退与重置。标签使用 ASCII 字母，可选按 QWERTY 键位交替使用双手。普通网格默认 9 × 9，行列键和尺寸可改，可跳过 3 × 3 细分。递归网格支持逐层布局 |
| 控件与搜索 | 对检测到的全部可见候选做文字、拼音和首字母检索，再按相关度限量显示。AT-SPI 提供控件名称和角色。`segment` 在同一张截图内组合 OCR 词框与轮廓，无法判断图标能否点击。多音字、无名称控件和自绘界面可能误匹配或漏检 |
| 显示器与坐标 | 通过 Hyprland 或 Sway 读取显示器布局，处理缩放、旋转和负坐标。普通导航覆盖当前输出，显示器选择会给所有输出加标签。导入和导出使用全局逻辑坐标 |
| [鼠标与滚动](pointer.md) | 通过 layer-shell 抓取覆盖层输入，使用虚拟指针发送点击、拖动、框选及滚轮事件。可在确认前用方向键微调、吸附到候选中心。组合点击需要虚拟键盘协议。Sway 上单点移动直接定位，平滑拖动在两种桌面均可用 |
| [Vim 文字模式](vim.md) | 基于 OCR 快照，支持滚动重读、连续编辑、字符查找、单行字面替换、块选复制、命名寄存器和移动录制。字形位置由词框估算。修改需显式启用并通过 AT-SPI 核验，限单行输入。Vim 命令只覆盖部分操作 |
| 配置与自定义模式 | 支持 TOML 全局设置、窗口配置、主题、识别参数和键位。程序启动使用参数数组。配置字段、动作名称和快捷键以 Keydex 示例为准，不能直接沿用完整 Neru 配置 |
| [服务与宏](daemon.md) | 可独立运行，也能用同一用户的 Unix 套接字控制服务。服务管理一个交互任务和最多四个并行只读查询。支持快捷键切换、事件筛选、可选的事件命令、重载和顺序宏 |

当前维护 Linux Wayland 上的 Hyprland 和 Sway。没有原生 X11、macOS、Windows 后端，也没有复刻 Neru 的整套 IPC 接口与窗口管理命令。OCR、轮廓检测和标签排布没有逐像素对照上游。

## 验证

在源码根目录运行。基础检查、后台服务测试和安装回退测试无需向当前桌面发送输入。

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
tests/config-files.sh target/release/keydex
tests/daemon-smoke.sh target/release/keydex
python3 tests/readme.py
python3 tests/detection.py target/release/keydex
python3 tests/perf.py target/release/keydex
./scripts/package.sh
tests/install-smoke.sh "dist/keydex-2.0.0-linux-$(uname -m).tar.gz"
```

服务测试检查 IPC、宏、事件命令、重载和子进程清理。`detection.py` 用合成画面与模拟 OCR 数据验证相邻按钮、窗口坐标、角色筛选和混合识别。`perf.py` 检查 50 至 5,000 个外部目标的命中数和标签上限，测量包含进程启动的 CLI 耗时。详见[基准结果和复测步骤](performance.md)。

打包脚本在 `dist/` 生成本机架构的二进制包、源码包及 SHA-256 清单。安装测试在临时 HOME 中验证安装、保留用户配置、升级与程序回退。Arch Linux 下运行 `tests/aur-smoke.sh` 检查配方生成和篡改检测，发布步骤见[发布指南](release.md)。

### 隔离桌面测试

脚本使用临时 HOME、独立的无头 Sway 和 D-Bus 会话。按 Arch Linux 的路径编写，需要 `sway`、`wtype`、`python`、`python-gobject`、`gtk4`、`dbus`、`at-spi2-core`、`grim` 和 `wl-clipboard`。真实英文 OCR 检查还需 Tesseract 和 `eng` 语言包。如使用个人语言目录，在运行脚本前设置 `export TESSDATA_PREFIX="$HOME/.local/share/keydex/tessdata"`。

```sh
tests/wayland-smoke.sh target/release/keydex
tests/pointer-smoke.sh target/release/keydex
tests/modes-smoke.sh target/release/keydex
tests/wayland-vim.sh target/release/keydex
tests/live-session.sh target/release/keydex
tests/daemon-wayland.sh target/release/keydex
```

| 脚本 | 检查内容 |
| --- | --- |
| `wayland-smoke.sh` | 四种定位模式、真实 AT-SPI 控件、第 513 项搜索、同位置别名、网格配置、连续选取、刷新和五种基础鼠标动作 |
| `pointer-smoke.sh` | 三击、带修饰键点击、三种鼠标键拖动、框选、中途取消和滚轮位移 |
| `modes-smoke.sh` | 长按滚动、自定义命令和预览、Vim 选区、剪贴板和双显示器移动。具备依赖时还运行真实英文和中文 OCR，中文用例需 chi_sim 和思源黑体 CN |
| `wayland-vim.sh` | 用固定 OCR 数据和真实 GTK 文本框验证改写、删除、粘贴、撤销和重做。检查不可编辑目标与已变化文本会被拒绝 |
| `live-session.sh` | 连续编辑、手动重读、滚动重读、微调及拖动两个端点、刷新后保持精调和预选动作 |
| `daemon-wayland.sh` | 模式切换与查询、宏中按 Enter 继续和按 Esc 取消 |

### Hyprland 快捷键测试

装有支持 Lua 的 Hyprland、labwc、wtype、D-Bus、Python、python-gobject、GTK 4、grim、Tesseract 和 eng 语言包时，运行 `tests/hyprland-smoke.sh target/release/keydex` 可在独立的嵌套会话中加载示例快捷键，验证 16 组绑定、窗口 OCR、网格、拖动、框选、自定义模式和三个新增快捷键的启动与退出。脚本默认使用 `/dev/dri/renderD128`，也可通过 `WLR_RENDER_DRM_DEVICE` 指定可访问的渲染设备。脚本在临时会话中启用按键符号匹配以适配 wtype 的虚拟键盘布局。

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
