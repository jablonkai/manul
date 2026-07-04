#!/usr/bin/env bash
# Syncs the custom Claude Code subagents into ~/.claude/agents/ from the
# agent-tools repo, where agents/<name>.agent.md is the source of truth. Each
# agent installs as <name>.md (Claude Code's expected extension). Mirrors
# do_claude_md: fetch to a temp file first so a failed download never clobbers
# an existing agent file. Uses 'gh' for authenticated (private-repo) access.
do_agents() {
  if ! have gh; then
    skip "custom agents" "gh (GitHub CLI) not installed"
    return
  fi

  local dest_dir="$HOME/.claude/agents"
  mkdir -p "$dest_dir"

  sync_agent() {  # agent-name
    local name="$1" tmp
    tmp=$(mktemp) || return 1
    if gh api "repos/${SOURCE_REPO}/contents/${AGENTS_PATH}/${name}.agent.md" \
         --jq '.content' | base64 -d > "$tmp" 2>/dev/null && [[ -s "$tmp" ]]; then
      mv "$tmp" "$dest_dir/${name}.md"
    else
      rm -f "$tmp"
      return 1
    fi
  }

  local name
  for name in "${AGENTS[@]}"; do
    run "agent ${name} → ${name}.md" sync_agent "$name"
  done
}

# Syncs the global Claude instruction file (~/.claude/CLAUDE.md) from the
# agent-tools repo, where instructions/CLAUDE.md is the source of truth.
# Uses 'gh' for authenticated access (works with private repos).
# Downloads to a temp file first so a failed fetch never truncates the
# existing global file.
do_claude_md() {
  if ! have gh; then
    skip "global CLAUDE.md" "gh (GitHub CLI) not installed"
    return
  fi

  local dest="$HOME/.claude/CLAUDE.md"

  sync_claude_md() {
    local tmp
    tmp=$(mktemp) || return 1
    if gh api "repos/${SOURCE_REPO}/contents/${CLAUDE_MD_PATH}" \
         --jq '.content' | base64 -d > "$tmp" 2>/dev/null && [[ -s "$tmp" ]]; then
      mkdir -p "$(dirname "$dest")"
      mv "$tmp" "$dest"
    else
      rm -f "$tmp"
      return 1
    fi
  }

  run "global CLAUDE.md → $dest" sync_claude_md
}
