# Keydex 常驻服务、事件和宏

普通快捷键仍然可以直接启动 `keydex hints` 或 `keydex grid`。需要在第二次按键时关闭覆盖层、观察状态或连续运行多个模式时，可以使用常驻服务。

## 先试用

在图形会话的终端里运行 `keydex daemon`。服务会在前台等待请求，可以按 Ctrl + C 结束。初次试用不需要配置文件。

另开一个终端，试试下面的命令。

```sh
keydex status
keydex query monitors
keydex run grid --dry-run
keydex toggle scroll
keydex cancel
keydex stop
```

| 命令 | 行为 |
| --- | --- |
| `keydex status` | 输出 JSON，包含运行状态、当前模式、宏名称和步骤。服务未启动时 `running` 为 `false` |
| `keydex run MODE [OPTIONS]` | 等待模式结束，转发这次操作的输出及错误。中途关闭调用进程也会取消任务 |
| `keydex toggle [MODE] [OPTIONS]` | 空闲时启动指定模式，省略时打开 hints。已有任务时取消它。服务在线时立即返回状态，离线时直接运行指定模式 |
| `keydex cancel` | 取消服务正在运行的模式以及宏的后续步骤，保留服务 |
| `keydex watch` | 每行输出一条 JSON 事件。Ctrl + C 结束观察 |
| `keydex query MODE [OPTIONS]` | 输出与 `--dump` 一致的 JSON，不打开覆盖层。支持 `hints`、`grid`、`recursive_grid`、`bisect`、`vim` 和 `monitors`，服务未启动时也可用 |
| `keydex reload` | 重新检查配置并加载宏。校验出错时保留上次通过检查的配置 |
| `keydex stop` | 取消任务，关闭事件流并停止服务 |

通过服务启动的任务读取服务启动或最近一次成功重载时的配置。中途重载不会改变已开始的宏。服务离线时，使用 `toggle` 的快捷键仍能打开模式，此时按 Esc 关闭。

服务一次处理一个交互任务。任务运行中仍能查询状态和取消。单独启动的 Keydex 进程不受这些命令控制。通过服务传递 `--config` 时请用绝对路径，需要从标准输入读取 `--targets -` 时直接运行独立命令。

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

每个内层数组是一条 Keydex 模式命令，省略开头的 `keydex`，参数逐项填写。宏仅接受模式和参数，不解析 shell 语法。每个宏包含 1 到 32 步。禁止宏嵌套、服务控制命令和 `--repeat`（`-r`）。按 Esc、执行出错或取消任务都会停止后续步骤。已经运行的操作不会撤销。

预览会打开交互界面，逐步输出所选坐标或动作。包含 `--dump` 的步骤直接打印数据。预览不会移动鼠标、点击、发送滚轮事件、更新剪贴板或启动自定义模式里的外部程序。

## 观察与自动启动

`keydex watch` 先发送 `status`，随后按发生顺序发送 `started`、`step`、`finished`、`cancelled`、`failed`、`reloaded` 或 `stopped` 事件。每条事件带有 `mode`、`macro` 和 `step`。失败时查看 `error` 字段。事件不转发 OCR 内容、剪贴板文本、目标 JSON 或完整参数。

服务通过 `$XDG_RUNTIME_DIR/keydex/daemon.sock` 通信。运行目录须为当前用户独占，套接字权限为 `0600`，两端都会验证用户身份。单个请求小于 128 KiB。脚本可直接在套接字上发送以换行结束的 JSON 参数数组，如 `["query","monitors"]`。每次连接发送一条请求，保持连接直到收到 `"Done"` 或包含 `Error` 的 JSON 对象。事件封装在 `Event` 字段中，命令结果位于 `Output.stdout` 和 `Output.stderr`。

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
