# Staff V2 Workspace Single-Session & Task Overview Visual Checks (EN)

`staff-knowledge-map-en` runs under English locale and `sapphire-night` dark theme, validating 100% English localization and sapphire-night tonal surface adaptation across all checkpoints (`01-three-pane-empty.png` through `07-narrow-overlay.png`).

| Screenshot | Expected |
| --- | --- |
| `01-three-pane-empty.png` | English 3-pane Staff workspace under Sapphire Night dark theme with New task input, Features menu, pulse bar, single-session chat, and empty Overview pane (no Progress Map DAG canvas or progress ring), zero Chinese copy leaks. |
| `02a-map-ready.png` | The right pane lists subtasks (AI and human checkpoints) without any Progress Map DAG canvas, Progress Map button, or Expand icon. |
| `02-map-created-approval-card.png` | The overview list shows pending subtasks with no Expand icon at the top and no Progress Map button at the bottom. Chat shows plan updates and an approval card with engine and model pickers. |
| `03-auto-progressed-hitl-card.png` | Two green steps complete across two turns in one session. The human checkpoint matches the approval card, with no DAG canvas or Expand button. |
| `03a-worker-permission.png` | After opening the Implement core subtask and expanding Task actions, center pane shows the Worker permission card for out-of-project Read (`outside.txt`) with Allow/Deny buttons; right pane Worker bar shows Needs Approval. |
| `03b-worker-declined.png` | After skipping the human question, the card disappears and the Worker bar explains missing approval/answer in English. The adapter receives a single decline. |
| `05-decisions-tab.png` | After returning to Overview tabs, Decisions tab shows English filter pills and permanent decision cards. |
| `06-radar-tab.png` | Features dropdown lists only Overview/Decisions/Files/Radar (no Progress Map entry); clicking Radar shows wish progress, goals, workers, and decision filters. |
| `07-narrow-overlay.png` | 980×760 narrow window showing floating overlay drawer with scrim and close button. |
