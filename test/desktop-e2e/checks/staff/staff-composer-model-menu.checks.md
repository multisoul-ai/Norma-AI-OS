# 幕僚模型和强度菜单（中文蓝宝石之夜）

运行 `bash scripts/desktop-e2e.sh staff-composer-model-menu --visual`。逐张查看下表原图。切换菜单期间保留首条回复、橙蓝图片和两行未发送草稿。检查已选项与键盘焦点可辨，菜单向上弹出、背景不透字，长名称不挤压勾选或越出窗口。

| 原图 | 必须核对 |
| --- | --- |
| `06-narrow-model-hint.png` | 620px 窄窗悬停时提示文字完整。打开菜单后提示消失，菜单内可见完整长名称。 |
| `01-default-with-draft.png` | 加号和项目选择器靠左，默认模型、默认强度和圆形发送箭头靠右。两行文字与图片、底栏分开。 |
| `02-model-menu-open-wrap.png` | 默认模型带勾选。GPT-5.4 和 GPT Fast Instant 可辨，完整超长模型名自然折行。 |
| `03-effort-menu-open.png` | GPT-5.4 已选，默认强度勾选，下方有低、中、高、极高四档。 |
| `04-selected-gpt54-xhigh.png` | 菜单已关闭，底栏选中 GPT-5.4 和极高。 |
| `05-long-model-linked-efforts.png`、`05-esc-closed.png` | 超长模型名在触发器内单行省略，强度复位为默认，展开仅含低、中两档。Esc 后菜单完全消失。 |
| `06-narrow-column-menu.png`、`06-outside-closed.png` | 620 × 780 窄窗下发送按钮可见，菜单完整留在窗口内，勾选长名称项。点击外部后菜单消失，草稿和图片仍在。 |
| `07-effort-hidden.png` | 选择 GPT Fast Instant 后强度按钮消失，其余控件仍对齐。 |
| `08-restored-default.png` | 恢复默认后模型和强度两个触发器均可见，原回复和图文草稿均保留。 |
| `09-empty-catalog-menu.png`、`09-empty-closed.png` | 重启加载空目录，仅保留默认模型，菜单显示默认勾选和空态说明，确认后正常关闭，无错误横幅。 |
| `10-project-list.png`、`10-project-end.png`、`10-project-selected.png` | 项目长名完整折行，方向键上移后末项完全可见，回到首个项目并确认后菜单收起，发送栏保持对齐。 |

脚本逐步核对 `staff_preferences.json` 中的模型、强度、默认覆写清除结果，并检查消息日志与图片文件。
