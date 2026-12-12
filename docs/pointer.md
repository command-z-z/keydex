# 鼠标动作、微调与网格

启动导航时用 `--action` 指定动作。例如，`keydex hints --action ctrl_click` 会给应用发送 Ctrl + 左键。标签出现后直接输入字母即可。若在普通选码时按住 Ctrl，Keydex 则会执行中键单击。

| 动作 | 参数值 |
| --- | --- |
| 左键、右键、中键单击 | `left_click`、`right_click`、`middle_click` |
| 左键双击、三击 | `double_click`、`triple_click` |
| Ctrl、Shift、Alt 加左键 | `ctrl_click`、`shift_click`、`alt_click` |
| 移动指针 | `move_mouse` |
| 按住左键、右键、中键拖动 | `drag`、`drag_right`、`drag_middle` |
| 从一个角拖到对角以框选 | `box_select` |

### 临时切换点击动作

在四种定位模式中，按 F2 预选 Ctrl + 左键、F3 预选 Shift + 左键、F4 预选 Alt + 左键。状态栏显示当前动作。再按同一个功能键可恢复启动时的默认动作。刷新识别目标会保留预选和微调设置。连续选取时，预选只用于下一次动作。拖动和框选保持指定的鼠标键，不使用这些预选。

例如在浏览器中按 Super + I，松开后按 F2，再输入链接标签，就可以向浏览器发送 Ctrl + 左键。若想中击，直接按住 Ctrl 输入标签。选中时按住 Shift 是右击，按住 Alt 是双击，按住空格只移动指针。

## 微调点击位置

按 Super + .，或运行 `keydex hints --precise`。在标签、网格、递归网格或二分模式中，也能在选点前按 `.` 临时开关微调。

1. 输入目标标签。若原操作需要 Enter 确认，用第一次 Enter 选定起始位置。
2. 状态栏出现 `FINE` 和坐标时，用方向键移动准星。坐标相对于当前显示器左上角。按 Tab 可吸附到最近的候选中心，搜索时只在匹配结果中找。没有候选时保留原位置。
3. 按 Enter 执行动作。例如按 Shift + Enter 并松开，可在调整后的位置右击。按 Backspace 或单按空格退回选点，按 Esc 取消。

普通定位时直接按方向键，也可从当前选区或屏幕中心开始微调。搜索框打开时，方向键先用于切换结果。可用下面的命令在终端练习。默认网格下依次按 `a a g`、右方向键、下方向键、Enter，会打印微调后的坐标。

```sh
keydex grid --precise --dry-run
```

## 网格和移动设置

用 `keydex grid --no-subgrid --dry-run` 练习，按 `a a` 直接输出左上大格的中心坐标。去掉 `--dry-run` 后会直接点击。加 `--precise` 则先进入微调。可在 `[grid]` 下设 `subgrid = false`，默认跳过细分。

要逐层更换递归网格布局，将 `[recursive_grid]` 下的 `keys` **替换**为 `levels = [["qw", "as"], ["abc", "def"]]`。按 `w` 选中第一层右上角，再按 `f` 选中第二层右下角。之后重复最后一层布局，按 Backspace 回退，按 Enter 确认。每个字符串表示一行，同一层行宽一致，每层总共使用 2 至 26 个不同的英文字母。

在 [TOML 配置](../examples/keydex.toml) 的相应表内修改这些字段。下面把大网格改成 2 行 3 列。两组键各需 2 至 26 个不重复的英文字母，忽略大小写。细分与固定的递归九宫格各用 9 个不同字母，按从左到右、从上到下的顺序排列。

```toml
[grid]
row_keys = "qw"
column_keys = "ert"
subgrid_keys = "qweasdzxc"

[recursive_grid]
keys = "zxcvbnmas"

[pointer]
precise = false
step_px = 1
accelerate = true
```

这组设置中，`w t` 选择右下大格，再按 `q` 选择其中的左上小格。`precise = true` 为定位模式默认开启微调。`step_px` 是单次移动的逻辑像素数，范围 1 至 100。长按方向键可以连续移动，默认加速，设 `accelerate = false` 可固定速度。通过后台服务运行时，修改后执行 `keydex config check && keydex reload`。

## 从起点拖到终点

尝试用 `keydex grid --action drag --dry-run` 练习选点。预览只输出坐标。准备操作时去掉 `--dry-run`。

1. 状态栏显示 `START` 时选起点。在网格中输入行、列字母，再选小格或按 Enter 确定大格中心。
2. 状态栏显示 `END` 时选终点。起点会保留标记。此时鼠标仍未按下，可以按 Esc 取消。
3. 确认终点后，指针移动到起点，按住指定按钮，滑到终点后松开。框选使用左键拖动，应用需要支持鼠标框选。

需要精确选择两个角时，可用 `keydex grid --action box_select --precise`。每个点都能分别微调并按 Enter 确认。

拖动也可使用 `hints`、`recursive_grid` 和 `bisect`。例如运行 `keydex hints --action drag` 后，如果两个目标分别标为 `A` 和 `S`，依次输入 `a`、`s` 即可将第一个拖到第二个。

## 移动速度和兼容性

`--smooth-ms` 接受 0 到 2000 毫秒。默认值 0 表示单点定位直接跳到目标，拖动用 180 毫秒。设为正数可调整时长，例如 `keydex grid --action box_select --smooth-ms 350`。

在 Hyprland 上，单点平滑移动从 `hyprctl -j cursorpos` 返回的位置开始。Sway 上或无法读取起点时，单点定位会直接移动到目标。拖动有明确的起止坐标，两种桌面都支持平滑拖动。

组合点击需要合成器提供 `zwp_virtual_keyboard_manager_v1`。Keydex 在同一 Wayland 连接上设置临时修饰键，发送点击，再释放修饰键。桌面快捷键或应用设置可能改变组合点击的效果。

## 平滑滚动

滚动模式默认使用普通滚轮。若想让内容逐渐移动，可在 `~/.config/keydex/config.toml` 里加入以下配置。

```toml
[scroll]
smooth = true
```

独立运行 `keydex scroll` 时直接读取新设置，使用后台服务时执行 `keydex reload`。每次滚动分八步发送，在约 56 毫秒内加速再减速。两种方式发送的总位移相同，应用对连续滚动和普通滚轮的换算可能不同。若某个应用不响应连续滚动，可改为 `smooth = false`。
