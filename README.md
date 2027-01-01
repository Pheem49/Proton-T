# Proton-T
[![Built with Rust](https://img.shields.io/badge/Built%20with-Rust-orange.svg)](https://www.rust-lang.org/)
[![Crates.io](https://img.shields.io/crates/v/proton-t.svg)](https://crates.io/crates/proton-t)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

**Proton-T is a smarter `cd` command**

It learns which directories you use most frequently, so you can "jump" to them in just a few keystrokes. Proton-T works on all major shells and uses a smart Frecency + Intent matching algorithm to understand your workflow.

![Proton-T Interactive Preview](assets/preview.png)

[Live Website](https://pheem49.github.io/Proton-T/) • [Getting started](#getting-started) • [Installation](#installation) • [Configuration](#configuration)

---

## Getting started

Proton-T uses simple commands to jump into directories or manage your database.

### Usage Table

| Command | Action | Description |
|:---|:---|:---|
| `t` | Global menu | Show interactive menu of suggested projects and recent paths (Global History) |
| `t <query>` | Jump to match | cd into highest ranked directory matching keywords |
| `t project <query>` | Jump to project | cd into developer workspace matching the query |
| `t backend` | Tag mapping | cd into directories tagged 'api', 'server', 'node', etc. |
| `t ..` | Go up | cd one level up |
| `t -` | Go back | cd into previous directory |
| `t <query><TAB>`| Tab completion | Autocomplete directory names from your database |
| `ti` | Directory explorer | Interactively browse and select subdirectories in current folder (like `ls` + `cd`) |
| `ti <query>` | Filtered explorer | Interactively browse matching subdirectories in current folder |
| `proton-t list` | View rankings | View current directory rankings text |
| `proton-t clean` | Clean database | Remove invalid/deleted directories from the tracking database |
| `proton-t remove <path>`| Remove path | Remove a specific path from the database |
| `proton-t save <alias> [path]` | Save a bookmark | Bookmark a directory (defaults to the current directory) under a short alias |
| `proton-t unsave <alias>` | Remove a bookmark | Delete a saved alias |
| `proton-t bookmarks` | List bookmarks | Show all saved aliases and the paths they point to |
| `proton-t update` | Update Proton-T | Update to the latest release from crates.io (use `--git` for GitHub `main`, `--force` to reinstall) |

### Examples

```bash
t                  # Browse top projects, recent paths, and frequent paths across your system
t foo              # Jump to the best match for 'foo'
t foo bar          # Add multiple keywords to narrow it down
t recent project   # Use intent keywords to jump to exactly what you need

ti                 # Explore subdirectories in the current folder (like interactive ls)
ti doc             # Explore matching subdirectories (e.g., 'docs')
```

### Bookmarks

Frecency is great once you've visited a place a few times, but some directories are worth a permanent shortcut regardless of how often you visit them — a client's repo with a long, unmemorable path, for example:

```bash
cd ~/work/client-xyz/backend-v2
proton-t save xyz          # bookmark the current directory as 'xyz'

t xyz                      # jumps straight there from anywhere, no fuzzy matching involved
proton-t bookmarks          # list every saved alias
proton-t unsave xyz         # remove it
```

An alias always takes priority over frecency and fallback matching when a query is a single word. If the bookmarked directory has since been deleted, `t <alias>` quietly falls back to a normal search instead of failing.

### Inline Autosuggestions

Proton-T includes fish/`zsh-autosuggestions`-style inline command suggestions powered by frecency and your current directory context:

- As you type any command (e.g. `git`, `cargo`, or `t proj`), Proton-T suggests the most relevant full command from your history (and falls back to `~/.zsh_history` / `~/.bash_history` on first use).
- Press **`→` (Right Arrow)** or **`End`** at the end of the line to accept the suggestion.
- **Zsh:** Displays dimmed inline ghost text after your cursor automatically. (If using `zsh-syntax-highlighting`, place `eval "$(proton-t init zsh)"` after it in `~/.zshrc`.)
- **Bash:** Press **`→`** at the end of the line to fill in the best suggestion.

*Read more about the matching algorithm [here](#matching-algorithm).*

---

## Installation

Proton-T can be installed easily across OSes. 

### 1. Install Script (Recommended)

**Linux / macOS / WSL (Bash/Zsh/Fish)**
```bash
curl -sSfL https://raw.githubusercontent.com/Pheem49/Proton-T/main/install.sh | sh
```

**Windows (PowerShell)**
```powershell
iex (Invoke-RestMethod https://raw.githubusercontent.com/Pheem49/Proton-T/main/install.ps1)
```
> [!NOTE]
> On Windows, you might need to run: `Set-ExecutionPolicy RemoteSigned -Scope CurrentUser` before running the installer script.

### 2. Manual Installation via Cargo (Crates.io)

If you have Rust installed on your machine, you can install Proton-T directly from crates.io:
```bash
cargo install proton-t
```
*(Alternatively, if installing from a local clone, run: `cargo install --path .`)*

### 3. Setup Proton-T on your shell

*Note: If you used the install scripts above, this step is handled automatically.*
Proton-T requires shell integration to track your directory history and provide the `t` and `ti` commands. 

**Bash / Zsh** (`~/.bashrc` or `~/.zshrc`)
```bash
# Add this to the end of your config file
eval "$(proton-t init bash)"  # or zsh
```

**Fish** (`~/.config/fish/config.fish`)
```fish
proton-t init fish | source
```

**PowerShell** (`$PROFILE`)
```powershell
proton-t init powershell | Out-String | Invoke-Expression
```

> [!IMPORTANT]
> **Why use `init`?** 
> The `init` command is essential for Proton-T's **Frecency Engine**. It overrides the default `cd` behavior to automatically track and rank every directory you visit. Without this, the ranking algorithm won't have the data it needs to stay accurate.

---

## Configuration

### Environment Variables

Environment variables can be used for temporary configuration. They must be set in your shell:

- `_PT_ECHO`
  When set to `1`, `t` and `ti` will print the matched directory before navigating to it.
- `PROTON_T_AUTOSUGGEST`
  Set to `0` to disable Proton-T's inline autosuggestions (useful if you already use `zsh-autosuggestions`).
- `PROTON_T_AUTOSUGGEST_STYLE`
  Customize the Zsh ghost-text highlight style (default: `fg=8`).

### Configuration File (`config.json`)

Proton-T automatically creates a configuration file at `~/.config/proton-t/config.json` after its first run.
You can open and edit this JSON file to customize its behavior:

| Key | Description | Default |
|:---|:---|:---|
| `search_roots` | Common directories to fallback onto when scanning for new paths. | `["~", "~/Downloads", "~/Documents", "~/Desktop"]` |
| `max_entries` | The maximum number of history entries allowed to prevent bloat. | `1000` |
| `exclude_list` | Globs and folder names to completely ignore. | `[".git", "node_modules", ".venv", "__pycache__"]` |
| `project_markers` | Files that signal that a directory is a workspace/project. | `["package.json", "Cargo.toml", ".git"]` |
| `max_fallback_depth` | How deep the fallback search should scan from search roots. | `3` |
| `fallback_timeout_ms` | Maximum time budget (in ms) for fallback directory scanning (`0` disables timeout). | `400` |
| `typo_tolerance` | Enable Damerau-Levenshtein typo-tolerant matching as a fallback when no normal match is found. | `true` |
| `autosuggestions` | Enable inline command autosuggestions and command history tracking. | `true` |
| `max_history_entries` | Maximum number of command history entries stored for autosuggestions. | `2000` |
| `preview_on_jump` | Show directory contents after jumping. | `true` |
| `tags` | Custom keyword groups. Typing any word in a group matches folders containing any word from that same group. | `{"backend": ["api", "server", "node", "backend", "go", "java"], "frontend": ["ui", "react", "web", "frontend", "client", "next", "vue"]}` |

Setting `tags` in your config replaces the defaults entirely (it doesn't merge), so include `backend`/`frontend` yourself if you want to keep them alongside your own groups:

```json
"tags": {
  "backend": ["api", "server", "node", "backend", "go", "java"],
  "data": ["etl", "pipeline", "spark", "data"]
}
```

With the above, `t data` will match folders like `etl-pipeline` or `spark-jobs` even if you've never visited them before.
---

## Matching Algorithm

Proton-T is designed to calculate intents, not just matching strings.

- **Frecency Engine:** Calculates the balance between frequency and recency. It ages gracefully, prioritizing active projects over forgotten ones.
- **Intent Engine:** Speak to your terminal. `t recent project` computes "What was that project I touched yesterday?" and instantly jumps there.
- **Project Awareness:** Projects (detected via `project_markers`) receive a **1.2x** algorithm boost naturally over regular folders.
- **Smart Fallback Discovery:** Never visited a folder? Proton-T scans your common `search_roots` breadth-first to find and bookmark matching new directories on the fly.
- **Tab Completion:** Pressing Tab after `t` keywords will suggest matching directory names based on your history and search roots.
