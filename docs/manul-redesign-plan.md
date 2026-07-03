> **Historical document** — this redesign plan predates the implementation and has drifted from it (e.g. `GROUPS` is now `SKILL_GROUPS`). See the README for current behavior.

# `manul` — az update-all.sh config-vezérelt újratervezése

> Név: **manul** (Pallas-macska) — a user választása; a `devup` munkanevet váltotta. A név szabad a gépen (`command -v manul` üres).

## Kontextus

A `scripts/update-all.sh` (~1200 sor) minden konfigurációt hardcode-ol: a 143 `gh skill` bejegyzést, a 11 android skillt, a step-listát, az init-csomagokat. Skill csak globálisan telepíthető. A cél: új név (**manul**), bash-sourced config fájl rétegekkel, névvel ellátott skill-csoportok (flutter, android, stb.), és projekt-szintű skill telepítés + frissítés.

**Már eldöntött kérdések (user):** név = `manul`; config = sima bash, amit a script source-ol; projekt mód = projekt fájl (`.manul.conf`) + globális registry.

**Kemény megkötés:** az `init` friss Mac-en, Homebrew előtt fut → a script maradjon **bash 3.2 kompatibilis** (nincs nameref/asszociatív tömb; `eval`-indirekció, mint a meglévő `add_csv`).

## Fájlok

| Fájl | Szerep |
|---|---|
| `scripts/manul.sh` | Az eszköz (`git mv` az update-all.sh-ból, utána refaktor). Egyetlen önálló fájl, beágyazott defaultokkal. |
| `scripts/update-all.sh` | ~15 soros deprecation shim: stderr-re figyelmeztet, majd `exec manul.sh "$@"`. |
| `~/.config/manul/config.sh` | User config — nem a repóban; `manul config` hozza létre beágyazott heredoc sablonból. |
| `~/.config/manul/projects` | Projekt registry — soronként egy abszolút út, `#` komment megengedett. |
| `<project>/.manul.conf` | Projekt config (a projekt repójába commitolva). |

**Defaultok szállítása:** a manul.sh-ba beágyazva, jelölt `DEFAULT CONFIG` szekcióként, ugyanabban a bash szintaxisban, mint a user config. Így megmarad az „egy fájlt másolsz `/usr/local/bin/manul`-ra és kész" tulajdonság, hálózat nélkül.

## Config rétegek (betöltési sorrend)

1. **Beágyazott defaultok** a scriptben (a mai tömbök tartalma + új változók).
2. **User config**: `load_user_config` source-olja a `${MANUL_CONFIG_DIR:-$HOME/.config/manul}/config.sh`-t, ha létezik. Sima bash szemantika → felülírás (`ENABLED_GROUPS=(base flutter)`) és bővítés (`SKILL_GROUP_base+=(…)`, `AGENTS+=(…)`) ingyen van. Állíthat: `SKILL_TARGETS`, `ENABLED_GROUPS`, `SKILL_GROUP_*`, `EXTRA_SKILLS`, `AGENTS`, `SKIP_STEPS`, `ANDROID_SDK_PACKAGES`, `FLUTTER_DIR`, `INIT_BREW_FORMULAS`, `INIT_BREW_CASKS`, `RTK_AGENTS`, `SOURCE_REPO`, `AGENTS_PATH`, `CLAUDE_MD_PATH`. Step-sorrend és `do_*` függvények script-tulajdonban maradnak.
3. **Projekt config** `.manul.conf`: `load_project_config` whitelist-tel csak a `GROUPS`, `EXTRA_SKILLS`, `TARGETS` változókat olvassa ki (előtörli, source-ol, átmásolja `PROJ_*`-ba).
4. **CLI** (`--only`/`--skip`) a legerősebb.

## Skill-csoportok

Reprezentáció: **csoportonként egy tömb, típus-prefixes bejegyzésekkel** — így egy csoport vegyesen tartalmazhat `gh skill`- és android-CLI-skillt:

```bash
SKILL_GROUP_android=(
  "gh:chrisbanes/skills|compose/compose-performance"
  "android:navigation-3"
  "android:adaptive"
)
ENABLED_GROUPS=(base kmp android flutter firebase obsidian genai video)  # = mai viselkedés
EXTRA_SKILLS=()   # csoporton kívüli egyedi bejegyzések
```

Default csoportosítás forrás-repo szerint (implementáláskor finomítható): `base` (anthropics + jablonkai/agent-tools + awesome-copilot + playwright + context7, ~26), `kmp` (chrisbanes, 17), `android` (a 11 `android:` skill), `flutter` (flutter + dart-lang, 20), `firebase` (12), `obsidian` (5), `genai` (PicsArt, 19), `video` (heygen, 15).

Új helper-ek (bash 3.2, `eval`-indirekció):
- `group_entries <group>` → `GROUP_ENTRIES[]` feltöltése a `SKILL_GROUP_<group>` tömbből
- `resolve_skills <groups…> -- <extras…>` → dedupe, majd szétválogatás `RESOLVED_GH_SKILLS[]` ("REPO|PATH", a mai `do_skills` formátuma) és `RESOLVED_ANDROID_SKILLS[]` (nevek) tömbökbe. Ismeretlen csoport → hiba; ismeretlen prefix → warning + skip.

## Step-konfiguráció

A `STEPS` registry (238–254. sor) és a sorrend marad a scriptben. Configba kerül:

```bash
SKIP_STEPS=()      # alapból kihagyandó step id-k
ANDROID_SDK_PACKAGES=(platform-tools emulator platforms/android-35 build-tools/35.0.0)
FLUTTER_DIR="$HOME/Utils/flutter"
SOURCE_REPO="jablonkai/agent-tools"; AGENTS_PATH="agents"; CLAUDE_MD_PATH="instructions/CLAUDE.md"
INIT_BREW_FORMULAS=("node|node" "pipx|pipx" "uv|uv" "gh|gh" "mo|tw93/tap/mole" "opencode|opencode" "kilo|kilo-org/tap/kilo" "rtk|rtk")
INIT_BREW_CASKS=("claude|claude-code" "copilot|copilot-cli" "codex|codex" "agy|antigravity-cli" "cursor-agent|cursor-cli" "kiro-cli|kiro-cli")
RTK_AGENTS=("Claude Code|claude|--global --auto-patch" "Cursor|cursor-agent|--agent cursor --global --auto-patch" "OpenCode|opencode|--opencode --global --auto-patch" "Codex|codex|--codex --global" "Copilot|copilot|--copilot --global --auto-patch")
```

Függvény-változások:
- `do_init` (882–1029): a hardcode-olt `ensure_brew_formula/cask` blokkok → ciklus a fenti tömbökön (`IFS='|' read`); rtk bekötés → ciklus `RTK_AGENTS`-en; SDK csomagok → `"${ANDROID_SDK_PACKAGES[@]}"`. A speciális `git` blokk (942–949) marad.
- `do_agents` (528–553), `do_claude_md` (560–582): literál repo-út → `repos/${SOURCE_REPO}/contents/${AGENTS_PATH}/…` ill. `${CLAUDE_MD_PATH}`.
- `should_run` (1153–1164): step fut ⇔ (ONLY üres VAGY id∈ONLY) ÉS id∉CLI-SKIP ÉS (id∈ONLY VAGY id∉SKIP_STEPS) — azaz a CLI-n kifejezetten kért step felülírja a config SKIP_STEPS-et. `SKIP_STEPS` validálása `valid_id`-vel (warning, nem hiba).

## Skill-gépezet refaktor

A `do_skills` (461–521) szétvágása, hogy a globális és projekt-telepítés közös kódot használjon:
- `install_or_update_gh_skill repo path dest_dir placement_args…` — a belső ciklus kiemelve: SKILL.md-létezés guard, `gh skill install … --force` (`run`-nal), `run_if_changed … gh skill update …`. A `--dir` vs `--agent/--scope` döntés a hívónál marad.
- `do_skills` — `resolve_skills` után a mai módon iterál `RESOLVED_GH_SKILLS`-en `SKILL_TARGETS` fölött (a `common`→`--agent universal --dir` remap és az update-split, 512–519, változatlan).
- `do_android_skills` (357–378) — `RESOLVED_ANDROID_SKILLS`-en iterál a statikus `ANDROID_SKILLS` helyett.

## Projekt mód

**`.manul.conf`** (a projekt gyökerében, commitolva):

```bash
GROUPS=(flutter firebase)
EXTRA_SKILLS=("gh:kepano/obsidian-skills|skills/defuddle" "android:adaptive")
TARGETS=(claude-code agents)   # opcionális; default: (claude-code agents)
```

**Cél-könyvtárak** — új `project_skills_dir target root`: `claude-code` → `<root>/.claude/skills`; `agents` → `<root>/.agents/skills`. Telepítés: `gh skill install "$repo" "$path" --dir "$dir" --force` (a `--dir` ellenőrzötten támogatott, nem kell `cd`); frissítés: `gh skill update "$skill" --dir "$dir" --all`. Android bejegyzés: `android skills add "$name" --agent=claude-code --project="$root"` (a `--project` ellenőrzötten létezik).

**Registry** — `~/.config/manul/projects`. Helper-ek: `registry_file`, `registry_list` (komment/üres sor szűrés; nem létező könyvtár → warning + kihagyás), `registry_add` (dedup), `registry_remove`.

**Új `projects` step** a `STEPS`-ben a `skills` után: `do_projects` végigmegy a registry-n, projektenként `load_project_config` + `resolve_skills` + telepítés/frissítés a `PROJ_TARGETS` könyvtárakba a közös helperrel. Üres registry → `skip`.

**Subparancsok** (az `init`-hez hasonló elő-dispatch, 1097–1105 kibővítve `case`-re):
- `manul project add [path]` (default `$PWD`; hiba, ha nincs `.manul.conf`), `remove [path]`, `list`
- `manul project init [path]` — kommentezett `.manul.conf` sablont ír (heredoc), majd regisztrál
- **Auto-regisztráció**: normál futás elején `find_project_root` felfelé sétál `$PWD`-től `.manul.conf`-ot keresve ($HOME/`/`-nél megáll); ha talál és nincs a registry-ben → `registry_add` + notice.

## CLI

```
manul [options] [step-id …]     # normál futás (változatlan szemantika)
manul init                      # bootstrap, változatlan
manul project add|remove|list|init [path]
manul config                    # user config létrehozása sablonból, ha nincs, majd ${EDITOR:-vi}; --path csak az utat írja ki
manul -l | -h | --only IDS | --skip IDS
```

`usage()` bővítése: subparancs-blokk, csoportlista (`GROUP_IDS` tömbből), config-helyek. `-l` jelölje a config által skippelt stepeket (`(skipped by config)`).

## Dokumentáció

- **README.md**: Setup (48–77) → `cp scripts/manul.sh /usr/local/bin/manul`; új szekciók: *Configuration* (rétegek, `manul config`), *Skill groups* (táblázat), *Per-project skills* (`.manul.conf` példa, `manul project add`, `projects` step); roll-out parancsok (62–64) → `manul claude-md` / `manul agents`; Bootstrapping → `manul init`; rövid *Migrating from update-all* megjegyzés (shim).
- **AGENTS.md**: layout táblában `scripts/manul.sh` sor; 11. sor „synced by `update-all`" → `manul`.
- **validate.sh**: nem néz a `scripts/`-be — nincs teendő, csak futtatni a doc-szerkesztés után.

## Implementációs sorrend

1. `git mv scripts/update-all.sh scripts/manul.sh` (history megmarad); shim létrehozása új `update-all.sh`-ként.
2. manul.sh teteje → jelölt `DEFAULT CONFIG` szekció: `SKILLS`/`ANDROID_SKILLS` → nyolc `SKILL_GROUP_*` + `GROUP_IDS` + `ENABLED_GROUPS` + `EXTRA_SKILLS`; step-paraméter változók hozzáadása; `SKILL_TARGETS`, `AGENTS`, `agent_skills_dir` marad.
3. `MANUL_CONFIG_DIR` feloldás + `load_user_config`; `group_entries` + `resolve_skills`.
4. `do_skills`/`do_android_skills` refaktor; `do_agents`, `do_claude_md`, `do_init`, `should_run` paraméterezése.
5. Projekt-gépezet: `find_project_root`, `load_project_config`, `project_skills_dir`, registry helper-ek, `do_projects`, `projects` step regisztrálása.
6. Subparancs-dispatch (`init`/`project`/`config`); sablon heredoc-ok; auto-regisztrációs hook.
7. `usage()`/`list_steps` frissítés.
8. Docs (README.md, AGENTS.md), majd `bash .github/scripts/validate.sh`.

## Verifikáció

- Szintaxis mindkét interpreteren: `bash -n scripts/manul.sh && /bin/bash -n scripts/manul.sh` (a `/bin/bash` a 3.2-es kompatibilitási kapu) + `bash -n scripts/update-all.sh`.
- `shellcheck scripts/manul.sh` (nincs telepítve — `brew install shellcheck` vagy kihagyás; a sourced configokra `# shellcheck disable=SC1090`).
- `scripts/manul.sh -h`, `-l` (16 step a `projects`-szel), `--only nosuch` → exit 2.
- Config-rétegek izoláltan: `MANUL_CONFIG_DIR=$(mktemp -d)` alá írt configgal (`ENABLED_GROUPS=(base)`, `SKIP_STEPS=(macos)`) → `--only skills` csak base skilleket iterál; `-l` a macos-t skippeltnek jelöli; `--only macos` mégis futtatja.
- Olcsó éles stepek: `--only macos` (csak check), `--only agents claude-md`.
- Projekt-flow scratch könyvtárban: `manul project init /tmp/proj` → `GROUPS=(flutter)` → `manul project list` → `--only projects` → `/tmp/proj/.claude/skills/flutter-*/SKILL.md` létezik → újrafuttatva idempotens (`gh skill update --dir`) → `manul project remove /tmp/proj`.
- Shim: `scripts/update-all.sh -l` deprecation stderr-re + step-lista stdout-ra.
