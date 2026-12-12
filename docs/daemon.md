# Keydex 常驻服务、事件和宏

普通快捷键仍然可以直接启动 `keydex hints` 或 `keydex grid`。常驻服务让你再按一次快捷键就能关闭覆盖层，改按另一组快捷键可直接切换模式。它也支持事件订阅和顺序宏。

## 先试用

在图形会话的终端里运行 `keydex daemon`。服务会在前台等待请求，可以按 Ctrl + C 结束。初次试用不需要配置文件。

另开一个终端，试试下面的命令。

```sh
keydex status
keydex query monitors
keydex query app
keydex query window
keydex run grid --dry-run
keydex toggle scroll
keydex cancel
keydex stop
```

| 命令 | 行为 |
| --- | --- |
| `keydex status` | 输出 JSON，包含运行状态、当前交互模式、宏名称、步骤和最近一次交互失败的 `last_error`。服务未启动时 `running` 为 `false` |
| `keydex run MODE [OPTIONS]` | 等待模式结束，转发这次操作的输出及错误。中途关闭调用进程也会取消任务 |
| `keydex toggle [MODE] [OPTIONS]` | 空闲时启动指定模式，省略时打开 hints。相同模式及参数关闭当前操作，参数或模式不同时直接切换。服务离线时直接运行指定模式 |
| `keydex cancel` | 取消服务正在运行的模式以及宏的后续步骤，保留服务 |
| `keydex watch` | 每行输出一条 JSON 事件。支持 `--event` 和 `--mode` 筛选。Ctrl + C 结束观察 |
| `keydex query MODE [OPTIONS]` | 输出与 `--dump` 一致的 JSON，不打开覆盖层。支持 `hints`、`grid`、`recursive_grid`、`bisect`、`vim` 和 `monitors`，服务未启动时也可用 |
| `keydex query app` | 当前应用的 `app_id`，Hyprland 使用窗口 class，Sway 优先使用 app_id |
| `keydex query window` | `window` 包含窗口进程号以及全局逻辑坐标 `x`、`y`、`width`、`height`，不输出标题。没有前台窗口时为 `null` |
| `keydex query cursor` | 输出指针的全局逻辑坐标 `x` 和 `y`。此查询仅在 Hyprland 可用 |
| `keydex reload` | 重新检查配置并加载宏。校验出错时保留上次通过检查的配置 |
| `keydex stop` | 取消任务，关闭事件流并停止服务 |

服务启动的模式异常退出或被取消时，服务会停止同组内仍在工作的截图、识别等辅助进程。自定义模式正常启动的应用会继续运行。

通过服务启动的任务读取服务启动或最近一次成功重载时的配置。中途重载不会改变已开始的宏。服务离线时，使用 `toggle` 的快捷键仍能打开模式，此时按 Esc 关闭。

服务一次处理一个交互任务。按 Super + I 打开标签后，可直接按 Super + Shift + I 切换网格，再按同一组快捷键关闭。比较的是模式和原始参数列表，参数顺序变化也会触发切换。切换时会取消原有宏尚未执行的步骤。通过 `run` 或 `macro` 请求第二个交互任务仍会报忙。

另有最多四个并行的只读查询，使用 `keydex query` 可在交互期间获取数据。`keydex cancel` 只取消交互任务，结束查询进程即可取消对应的查询。查询看到的是当时的画面，使用截图的查询可能把当前覆盖层也识别进去。单独启动的 Keydex 进程不受服务控制。通过服务传递 `--config` 时请用绝对路径，需要从标准输入读取 `--targets -` 时直接运行独立命令。

## 组合多个模式

在 `${XDG_CONFIG_HOME:-$HOME/.config}/keydex/config.toml` 中增加一个 `[macros]` 表。下例先通过网格移动鼠标，再在指针位置进入滚动模式。

```toml
[macros]
read = [
  ["grid", "--action", "move_mouse"],
  ["scroll"],
]
```

```sh
keydex reload
keydex macro read --dry-run
keydex macro read
```

每个内层数组是一条 Keydex 模式命令，省略开头的 `keydex`，参数逐项填写。宏仅接受模式和参数，不解析 shell 语法。每个宏包含 1 到 32 步。禁止宏嵌套、服务控制命令和 `--repeat`（`-r`）。在滚动或自定义模式中，按 Enter 完成本步并进入下一步。最后一步按 Enter 正常结束整个宏。按 Esc 退出模式、执行出错或取消任务都会停止后续步骤。已经运行的操作不会撤销。

预览会打开交互界面，逐步输出所选坐标或动作。包含 `--dump` 的步骤直接打印数据。预览不会移动鼠标、点击、发送滚轮事件、更新剪贴板或启动自定义模式里的外部程序。

## 可选事件命令

服务可在模式开始、结束、失败和配置重载后调用指定程序。默认不运行任何事件命令。下例使用 `notify-send` 提示操作失败。只配置需要的事件即可。

```toml
[hooks]
on_failure = ["notify-send", "Keydex", "操作失败，请运行 keydex status 查看原因"]
# on_mode_enter = ["/absolute/path/to/show-mode"]
# on_mode_exit = ["/absolute/path/to/hide-mode"]
# on_config_reload = ["notify-send", "Keydex", "配置已重载"]
```

先执行 `keydex config check`，通过后执行 `keydex reload`。每个命令必须是参数数组，首项为程序名或绝对路径，最多 32 项、合计最多 8192 字节。Keydex 直接启动程序，参数中的变量和通配符保持原样。请只使用可信任的程序和配置。

- `on_mode_enter` 在服务启动交互步骤后触发，`on_mode_exit` 在该步骤结束时触发。失败时先触发退出，再触发 `on_failure`。取消不会触发失败。宏中的每一步沿用宏开始时的配置。
- `on_config_reload` 仅在成功重载后触发，使用新配置。查询、`--dump`、`--dry-run` 和独立运行的模式都不会触发事件命令。
- 命令可以读取 `KEYDEX_EVENT`（上述四个事件名称之一）、`KEYDEX_MODE`（模式类型，重载时为空）和 `KEYDEX_RESULT`（`started`、`finished`、`cancelled`、`failed` 或 `reloaded`）。Keydex 不传递输入内容、目标数据、剪贴板、错误原文和命令行参数，仅保留必要的会话环境。命令的标准输入、输出和错误均连接到空设备。
- 服务按顺序一次运行一个事件命令，启动间隔至少 50 毫秒，每个命令限时两秒。最多排队 16 条，队满时跳过新事件，停止服务会丢弃尚未执行的命令。请勿启动后台常驻程序。继承 `KEYDEX_HOOK` 标记的命令只能通过 Keydex CLI 向服务发送 `status` 和 `query`，防止递归触发。

## 观察与自动启动

`keydex watch` 先发送 `status`，随后按发生顺序发送 `started`、`step`、`finished`、`cancelled`、`failed`、`reloaded` 或 `stopped` 事件。每条事件带有 `mode`、`macro`、`step` 和 `query`。只读查询的事件中 `query` 为 `true`。可用逗号列出多个事件或模式，两个条件同时生效，首条状态也会被筛选。

```sh
keydex watch --event failed,cancelled --mode hints,vim
keydex watch --event started,finished
```

使用快捷键时，`toggle` 立即返回任务启动状态。后台执行失败时可用 `keydex status` 查看 `last_error`，下一次交互开始时该字段会清空。失败事件的 `error` 字段和后台服务日志中的快捷键故障提示仅提供简要原因，不转发 OCR 内容、剪贴板文本、目标 JSON 或完整参数。需要原始错误时，在终端使用 `keydex run MODE` 重试。

服务通过 `$XDG_RUNTIME_DIR/keydex/daemon.sock` 通信。运行目录须为当前用户独占，套接字权限为 `0600`，两端都会验证用户身份。单个请求小于 128 KiB，连接后应在两秒内发送完整的请求行。服务最多暂存 32 条未收完的请求，等待期间可照常切换或取消模式。脚本可直接在套接字上发送以换行结束的 JSON 参数数组，如 `["query","monitors"]`。每次连接发送一条请求，保持连接直到收到 `"Done"` 或包含 `Error` 的 JSON 对象。事件封装在 `Event` 字段中，命令结果位于 `Output.stdout` 和 `Output.stderr`。

要使用 [systemd 用户服务](../examples/keydex.service)，先将可执行文件安装到 `~/.local/bin/keydex`，再在项目目录执行下列命令。已启动的前台服务需先停止。

```sh
install -Dm644 examples/keydex.service ~/.config/systemd/user/keydex.service
systemctl --user daemon-reload
systemctl --user enable --now keydex.service
```

示例跟随 `graphical-session.target`。服务需要当前图形会话的环境变量。若 Hyprland 会话未向 systemd 导入这些变量，可在会话启动后执行下面两条命令。Sway 使用 `SWAYSOCK` 替换 `HYPRLAND_INSTANCE_SIGNATURE`。

```sh
systemctl --user import-environment WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE
systemctl --user restart keydex.service
```

更新可执行文件后重启服务。想关闭自动启动时运行 `systemctl --user disable --now keydex.service`。
