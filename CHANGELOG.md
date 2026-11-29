# Changelog

## 0.2.0

- Add private personal profiles with preferences, learnings, and engineering
  defaults. Scope entries to a language, a project, or both.
- Load private memory through Codex and Cursor user hooks across registered and
  unregistered projects. Codex refreshes on each prompt. Cursor loads memory
  asynchronously when a conversation opens.
- Link each computer's revocable bearer token to a personal profile. Existing
  tokens retain catalog access. Issue a profile-linked token to access personal
  memory. Add `/personal-memory` to the reverse proxy routes.
- Add GitHub Copilot setup instructions, an English README, and release
  verification and privacy documentation.

## 0.1.0

- Introduce the four MCP tools for project discovery, search, evidence retrieval,
  and investigation recording, plus Markdown export and a synthetic demo.
- Support authenticated self-hosting, shared project context, published business
  rules, and task coordination hooks for Codex and Cursor.
