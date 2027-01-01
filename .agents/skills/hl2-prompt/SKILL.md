---
name: hl2-prompt
description: Sets up the installed command line agent (Claude Code or OpenCode) that carries out what the player says with `say` in HL2-RS as one request with console commands, while no agent session is active. Use when the user invokes /hl2-prompt or asks to set up `prompt` or `prompt_agent` in the game.
disable-model-invocation: true
---

# Set up the agent for single requests

This is done once. `say <text>` in the game (`prompt` is another name for it) then runs without
this skill, unless an `/hl2-session` is active, which gets the text instead. For a long conversation that may also
change the code, use `/hl2-session` instead.

1. Find the installed agents: `claude --version`, `opencode --version`. Neither: tell the user
   to install one and sign in with its own program; never ask for a key or a password.
2. Try one harmless request outside the game, so that sign-in problems show now:
   - `claude -p --tools "" -- "Say ok."` (sign in: `claude auth login`)
   - `opencode run --model opencode/muse-ember-1.1-free --variant medium -- "Say ok."` (the game pins
     this free model at medium, so no sign-in or API key is needed; without the pin OpenCode uses the
     player's default provider and model, which may need one)
3. In the game's developer console: `prompt_agent claude` or `prompt_agent opencode`. It is
   saved; `prompt_agent none` turns it off. For OpenCode, `prompt_agent opencode [model
   [variant]]` also chooses the model and effort (for example `prompt_agent opencode muse high`;
   `muse` is Muse Ember 1.1 Free, a bare name is OpenCode's own model, or a full
   `provider/model`; `prompt_agent opencode default` resets to Muse Ember 1.1 Free at medium).
4. Tell the user:
   - `say make this wall brick` from the console, or a key: `bind F7 "say ..."`. The console shows
     who got it: `Player to OpenCode: ...`. From now on ordinary chat starts a request too.
     Scripts, config files, map logic and RCON start none.
   - The text goes to the agent's provider; the snapshot (position, angles, geometry), the
     console's recent lines and the commands list are offered on demand and upload only if the
     agent reads them (pictures via its `look` tool). Each request costs what the agent's plan charges.
   - Prompts sent while one runs wait their turn, up to five. `prompt_cancel` stops the running one,
     `prompt_cancel all` those that wait too. `prompt_time_limit` (seconds, 120) and `prompt_max_commands`
     (40) limit it.
   - The agent has console commands, the snapshot's pictures, and reads and edits the running
     map's extension files, the catalogs they share (`plugins/hl2-map-extensions/entities/`) and, in a checkout,
     `docs/backlogs/prompt-backlog.md`. It has no other files, shell or web.
     It may not run `quit`, `exec`, `bind`, `alias`, RCON settings, `prompt` and a few like
     them. Cheats work, after `sv_cheats 1`, which it may set.

Faults it finds and cannot fix go to `docs/backlogs/prompt-backlog.md`; the head of that file has the rules. Whoever fixes one in
the code takes the entry out.

The fixed instruction (`plugins/hl2-debug/src/prompt/instruction.md`) and the command notes
(`commands.md` beside it) are built into the game; it adds the list of its own commands.
The refused commands are one table in `plugins/hl2-debug/src/prompt.rs`.
