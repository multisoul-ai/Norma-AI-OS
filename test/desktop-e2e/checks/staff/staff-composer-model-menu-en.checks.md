# Staff model and effort menus in English (Ink Black)

Run `bash scripts/desktop-e2e.sh staff-composer-model-menu-en --visual`. Open every original PNG below. Until restart, the initial reply, orange and blue thumbnail, and two-line draft must remain intact. Check that menus open upward, have opaque backgrounds, and distinguish keyboard focus from the selected value.

| Screenshot | What to verify |
| --- | --- |
| `06-narrow-model-hint.png` | The model hint fits in the 620px window. It disappears on opening the menu, where the full model name wraps. |
| `01-default-with-draft.png` | Add and project controls sit on the left. Default model, Default effort, and the circular Send button sit on the right. The thumbnail, two lines of text, and footer have separate space. |
| `02-model-menu-open-wrap.png` | Default model is checked. GPT-5.4 and GPT Fast Instant are legible. The full long name wraps without touching the checkmark. |
| `03-effort-menu-open.png` | GPT-5.4 is selected. Default effort is checked, with Low, Medium, High, and Extra High available. |
| `04-selected-gpt54-xhigh.png` | The menu closes and the footer shows GPT-5.4 and Extra High. |
| `05-long-model-linked-efforts.png`, `05-esc-closed.png` | The long name truncates to one line in the trigger. Effort resets to Default effort with only Low and Medium available. Escape closes the menu. |
| `06-narrow-column-menu.png`, `06-outside-closed.png` | At 620 × 780, Send remains visible and the menu stays inside the window with the long model checked. Clicking outside closes the menu without disturbing the draft or attachment. |
| `07-effort-hidden.png` | GPT Fast Instant hides the effort control. Other controls remain aligned. |
| `08-restored-default.png` | Default model and Default effort both return. The original reply, image and draft are intact. |
| `09-empty-catalog-menu.png`, `09-empty-closed.png` | After restart, the empty catalog shows only the checked Default model and an empty-state message. Enter dismisses the menu without an error banner. |
| `10-project-list.png`, `10-project-end.png`, `10-project-selected.png` | Long project names wrap in separate rows. Up scrolls to the full last row. Choosing the first project closes the menu and preserves footer alignment. |

The scenario checks each selection and reset in `staff_preferences.json`, plus the workspace message log and attachment files.
