# Keydex 1.0.0

用键盘操作 Hyprland 或 Sway 桌面。可以直接点击按钮、按拼音搜索控件、滚动页面、拖动文件，也能在屏幕文字上使用 Vim 键位选字和复制。

![Keydex 在 Hyprland 上为 GTK 计算器测试窗口的 20 个按钮分配字母标签](docs/hints.png)

按下 **Super + I** 后松开，等标签出现。图中输入 `g` 就能点数字 7，依次按 `k`、`s` 能点数字 4。标签显示为大写，输入时无需 Shift。输完第一个字母，不匹配的标签会消失。

Keydex 是 [Neru](https://github.com/y3owk1n/neru) 桌面导航功能的 Rust 移植，日常使用无需 Neru 或 Go。参阅[版本说明](CHANGELOG.md)和[移植范围与测试](docs/porting.md)。

## 安装与试用

需要 Linux Wayland、`hyprctl` 或 `swaymsg`，合成器需支持 layer-shell 和虚拟指针。Arch Linux 上的基础运行库包括 `cairo`、`libxkbcommon`、`at-spi2-core`、`glib2`。可按用途添加以下依赖。

| 用途 | Arch Linux 软件包 |
| --- | --- |
| 轮廓识别和截图 | `grim` |
| 识别中文、英文屏幕文字 | `grim`、`tesseract`、`tesseract-data-chi_sim`、`tesseract-data-eng` |
| Vim 复制、粘贴 | `wl-clipboard` |
| 编辑应用内文本 | `wtype`，应用还需提供 AT-SPI 可编辑文本接口 |

**从二进制包安装**时，在存放压缩包的目录运行以下命令。

```sh
tar -xzf "keydex-1.0.0-linux-$(uname -m).tar.gz"
cd keydex-1.0.0
./install.sh
```

安装脚本会校验包内文件，将程序装到 `~/.local/bin/keydex`，仅在配置文件不存在时写入示例。升级时保留上一份不同的可执行文件。需要回退时在同一目录运行 `./install.sh --rollback`，配置需自行备份和恢复。若已启用用户服务，升级或回退后运行 `systemctl --user restart keydex.service`。

**从源码构建**需要 Rust 1.92 或更新版本、Cargo、pkg-config 和上述基础库的开发文件。在仓库根目录执行 `cargo build --release --locked`，即可直接运行 `./target/release/keydex`。需要安装包时运行 `./scripts/package.sh`，在 `dist/` 下得到二进制包、源码包和 `SHA256SUMS`。

**第一次试用**建议在图形会话的终端运行以下命令。下文假设 `~/.local/bin` 已在 PATH 中。

```sh
keydex doctor
keydex grid --dry-run
```

网格出现后依次按 `a a g`，终端会输出目标坐标。按 Esc 取消。加上 `--dry-run` 会显示 `PREVIEW`，只输出选择结果或操作计划，不点击、不输入、不改变剪贴板，也不执行自定义命令。预览文字模式仍会识别屏幕，终端输出可能含有敏感文字。

## 快捷键

把 [Hyprland Lua 示例](examples/hyprland.lua) 中需要的绑定加入配置，已有同名绑定时更新原行。Sway 可绑定同一组命令。若已将 Caps Lock 映射成 Super，也可以使用 Caps Lock。通过快捷键唤起能保留目标应用的前台焦点。

以下是示例绑定及对应的独立命令。示例在模式名前加了 `toggle`。常驻服务在线时，再按快捷键可取消当前任务。服务离线时仍能直接启动模式，按 Esc 退出。

| 快捷键 | 独立命令 | 如何操作 |
| --- | --- | --- |
| Super + I | `keydex hints` | 输入目标旁的 1 至 3 个字母 |
| Super + Shift + I | `keydex grid` | 输入大格的行、列字母，再在九宫格内选一个位置。也可按 Enter 选大格中心 |
| Super + Ctrl + I | `keydex bisect` | 用 `h j k l` 保留左、下、上、右半区，或用 `y u b n` 选左上、右上、左下、右下。Enter 确认 |
| Super + Alt + I | `keydex recursive_grid` | 用 `rty`、`fgh`、`vbn` 对应九宫格三行，逐次缩小选区，Enter 确认 |
| Super + / | `keydex hints --search` | 按名称、拼音或首字母找控件 |
| Super + Shift + S | `keydex hints --repeat` | 每次选中后重新扫描，Esc 结束 |
| Super + Shift + D | `keydex grid --action drag` | 依次选起点和终点，按住左键拖动 |
| Super + Shift + B | `keydex grid --action box_select` | 依次选矩形两角，应用需支持框选 |
| Super + O | `keydex scroll` | 在当前指针位置滚动 |
| Super + Shift + V | `keydex vim` | 在识别出的文字上移动、选取、复制 |
| Super + Alt + V | `keydex vim --edit` | 在可验证的文本框内修改文字 |
| Super + P | `keydex monitor` | 输入显示器标签，指针移到该屏中心，不点击 |
| Super + Shift + R | `keydex mode read` | 使用示例配置中的阅读模式 |

## 定位与鼠标动作

前四种定位模式可用 Tab 切换。Backspace 删除一个字母或撤回一步，单按空格重置。假设目标标签是 `AS`，按下最后一个字母时决定动作。如果用 Enter 确认，按住同样的键再按 Enter 即可。

| 按键 | 动作 | 对应的默认参数 |
| --- | --- | --- |
| 直接输入 `as` | 左键单击 | `--action left_click` |
| 按住 Shift 输入 `as` | 右键单击 | `--action right_click` |
| 按住 Ctrl 输入 `as` | 中键单击 | `--action middle_click` |
| 按住 Alt 输入 `as` | 双击 | `--action double_click` |
| 按住空格输入 `as` | 只移动指针 | `--action move_mouse` |

松开修饰键后才执行，松开前仍可按 Esc 取消。要给应用发送 **Ctrl + 左键**，运行 `keydex hints --action ctrl_click`，直接输入标签。三击、其他组合点击和右键或中键拖动见[鼠标动作说明](docs/pointer.md)。

拖动时按 `START` 和 `END` 提示选两个点，选完终点才会按下鼠标。可先用 `keydex grid --action drag --dry-run` 练习。用 `--smooth-ms 350` 调整移动时长。单点平滑移动需要 Hyprland 提供指针起始坐标。

### 找不到按钮时

在标签模式按 `/`，输入 `shezhi` 或 `sz` 搜索“设置”。Tab、向右或向下切换到下一项，向左或向上返回上一项，Enter 选中。搜索时空格用于输入，Esc 返回标签。也可在启动时过滤目标。

```sh
keydex hints --search sz
keydex hints --role button --text 保存 --dump
keydex hints --strategy vision --lang chi_sim+eng --dry-run
```

- 默认 `auto` 优先读取前台窗口的 AT-SPI 控件。普通标签检测无可见结果时尝试图像轮廓，再回退到网格。文字搜索缺少可用名称时可能调用 OCR。
- `--strategy axtree` 用于读取无障碍树，`contour` 提取图像轮廓，`vision` 识别画面中的文字。只有轮廓的标签没有控件名。标签没有可搜索文字时，按 `/` 可能触发截图识别。需要避免截图时，使用 `--strategy axtree`、网格或二分模式。OCR 识别期间也可按 Esc 取消。
- 页面变化后按 F5 或 Ctrl + R 刷新实时标签。设置 `--refresh-ms 1500` 可在空闲时定期刷新，间隔至少 500 毫秒，0 关闭。正在输入标签、搜索或选择拖动终点时暂停自动刷新。
- `--repeat` 或 `-r` 适用于四种定位模式。配置已开启连续选取时，`--once` 可临时只选一次。

### 滚动与文字

先按住空格选码，把指针移到要滚动的区域，再按 Super + O。`j` 向下，`k` 向上，`h`、`l` 左右滚动。支持方向键和长按。`3j` 向下三格，`d`、`u` 分别向下、向上滚六格，`gg`、`G` 分别向上、向下滚 100 格，实际距离取决于应用。

**复制文字**时按 Super + Shift + V，等 OCR 完成。按 `/` 输入搜索词，Enter 跳到结果，`n` 找下一处。也可按 `s` 输入词标签。用 `yiw` 复制当前词，`yy` 复制一行，或用 `v` 选择、`hjkl` 移动、`y` 复制。Vim 使用文字快照，二分模式处理屏幕位置。页面变化后请重新唤起。

**编辑默认关闭**。可先运行 `keydex vim --edit --dry-run` 练习。开启编辑后，`ciw` 改写当前词，输入后按 Enter 确认。`x`、`dd` 等删除命令会直接执行。Keydex 需通过 AT-SPI 核对文本框、焦点和实际文字。验证失败时会停止，定位点击可能已经改变插入点。密码框和终端不在支持范围内。使用前请阅读 [Vim 移动、块选和编辑说明](docs/vim.md)。

## 配置、常驻服务与宏

`keydex config path` 显示配置位置，默认是 `~/.config/keydex/config.toml`。`keydex config check` 校验设置。文件须归当前用户所有，组和其他用户不可写。已有旧配置时，可从 [TOML 示例](examples/keydex.toml) 按需合并设置。显式命令行参数优先于应用配置，应用配置优先于全局默认值。

- `[hints]` 和 `[vim]` 可设识别语言。示例使用 `chi_sim+eng`，无配置时默认 `eng`。可将所需的 `.traineddata` 一起放在 `~/.local/share/keydex/tessdata/`。显式设置的 `TESSDATA_PREFIX` 优先。
- `[theme]` 控制标签字体、字号与颜色。`[pointer]` 设置移动时长，`[scroll]` 可启用平滑滚动。用 `[apps."kitty".theme]` 等表按 Hyprland 窗口 class 或 Sway app_id 覆盖设置。
- `[modes.read]` 定义阅读模式。`hjkl` 滚动，`f`、`r`、`m` 在指针位置执行左、右、中键单击，`F` 双击，`t` 三击，`c`、`s`、`a` 为 Ctrl、Shift、Alt 加左键。也可把单个字母或数字绑定到程序参数数组，如 `z = ["kitty", "--title", "Work"]`。按键会启动该程序，请只使用信任的配置。

在图形会话中运行 `keydex daemon`，另开终端运行 `keydex status` 查看状态，`keydex watch` 观察事件。修改配置后用 `keydex reload` 加载。示例宏 `keydex macro point_read` 先通过网格移动指针，再进入滚动模式。用 `keydex cancel` 取消当前任务，`keydex stop` 结束服务。自动启动、IPC 和宏语法见[服务说明](docs/daemon.md)。

## 导出与导入目标

`--dump` 输出 JSON，不打开覆盖层。`keydex monitor --dump` 列出各屏幕及标签，`keydex vim --dump` 输出 `words` 数组。独立命令可通过 `--targets -` 从标准输入读取目标。矩形使用桌面全局逻辑像素，`x`、`y` 是左上角坐标。

```sh
printf '%s\n' '{"hints":[{"x":100,"y":100,"width":136,"height":36,"title":"设置","role":"button"}]}' \
  | keydex hints --targets - --dry-run
```

标签模式会忽略中心在当前显示器之外的目标。用 `--alphabet asdfghjkl` 修改字母表，`--reverse` 生成等长短码并优先改变首字母。最多显示 512 个标签，也受字母表三次方容量限制。静态目标不能刷新，Vim 编辑仅接受实时画面。
