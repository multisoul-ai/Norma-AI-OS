# Staff `/` Skills & `/clear` Conversation Reset (English Ink Black)

Run `bash scripts/desktop-e2e.sh staff-skills-and-clear-en --visual`. Inspect each key screenshot below.

| Image | What to verify |
| --- | --- |
| `01-slash-menu.png` | Typing `/` opens an opaque floating menu above the composer showing `/clear`, `demo-polish`, and `demo-audit` without garbled text bleed-through. |
| `02-skill-and-plain.png` | Sending `/demo-polish` triggers the skill-backed reply, followed by a plain chat turn without skill leakage. |
| `03-missing-skill-error.png` | Submitting `/missing-skill` shows a clear unavailable error banner while preserving the draft in the composer. |
| `04-clear-confirm-modal.png` | Submitting `/clear` opens the confirmation modal explaining what is wiped vs preserved, with Cancel and Clear Conversation buttons. |
| `05-after-clear.png` | Confirming resets the center chat to the empty welcome state while keeping `Keep Wish` on the left and the Progress Map on the right intact. |
| `06-after-restart.png` | Restarting keeps the chat cleared with no restored history or summary, and a fresh turn starts from a blank context. |
