# Rules for coding agents

After ANY change:

1. Add a `CHANGELOG.md` entry.
2. Update the CURRENT STATE section of `DEV-CHEATSHEET.md` in place, if that file exists locally (it is gitignored and only exists in the owner's checkout).
3. Say in your reply that you did both.

Never commit secrets (API keys, EOS/Epic credentials or tokens, `.env` contents, personal data).
Don't commit or push without the owner's OK.

Project overview and handoff instructions: `HANDOFF-PROMPT.md` (repository root).
What works / what's next: `DEVELOPMENT_STATUS.md` (repository root).
