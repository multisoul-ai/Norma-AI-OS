# 卡片间距与终端分屏

运行 `bash scripts/desktop-e2e.sh canvas-card-panes --visual`，逐一查看原图。

- `empty.png` 中文墨黑，24 px，空画布不能分屏。
- `right.png` 两张终端等宽，左侧长文本和右侧独立输出同时可见。
- `panes.png` 左侧长输出折行，右侧上、下终端各自显示不同标记。
- `closed.png` 关闭右下终端后，右上终端占满右列，左侧输出保留。
- `reopened.png` 再次向下分屏，右下新终端独立输出 REOPENED。
- `minimum.png` 连减七次停在 0 px，减号禁用，分区相接且不重叠。
- `maximum.png` 连加十三次停在 48 px，加号禁用，横纵间距同步增大。
- `spacing.png` 减至 20 px，菜单仍可操作，分区保持。
- `restored.png` 英文蓝宝石之夜，重启后保留三分区和 20 px。
- `grid.png` 菜单收起，三列等宽，保留全部终端。
