# Demo project: spec-driven changes with xforge

[中文](README.md)

A very small Python library (`src/textkit`) with a spec baseline, an interface baseline, unit tests and a few
black-box tests, to demonstrate the **xforge** flow pack. xforge is the built-in pack that ships with the flow
library (`crates/flow/packs/xforge/`; its conventions and the details of each station are in its `README.md`):
proposal and specs, interface increments, design and work packages, implementation per work package,
verification, and archiving into the baselines; by risk it takes one of three paths, quick, solid or major.

This project has everything xforge uses: governance files, principles, a verification script, a verify menu
(including the `blackbox` that two-track development needs), and two baselines. Your own project can use
xforge's quick with none of this (§0 of the pack's `README.md`); add what you want as you need it, following
what is here.

## Setup

```sh
cp -R examples/xforge /tmp/xforge-demo && cd /tmp/xforge-demo
git init -q -b main && git add -A && git commit -qm base
```

Open `/tmp/xforge-demo` as a project in Harnix and **trust** it: a flow starts processes only in a trusted
project (the command gate runs the tests).

To make xforge visible in flows:

- The Harnix app mounts xforge as a built-in pack by default (the flow library's `bundles` feature), so the
  flow list of the flow space already has `xforge/quick`, `xforge/solid` and `xforge/major`; there is nothing
  to do.
- If your application did not mount it, or you want to change the pack: copy it into the project's own flow
  pack directory; the copy in the project is then the xforge this project uses (it overrides the built-in one):

  ```sh
  mkdir -p .harnix/flows && cp -R <Harnix repository>/crates/flow/packs/xforge .harnix/flows/
  ```

If you only want to add a few lines of practice to one station, you need not copy the whole pack: write
`.harnix/flows/xforge/skills/<station>/local.md` (with no `bundle.yaml` in the directory), and it is appended
to that station's skill.

The model of the three lines is in `lines` of `.harnix/governance/xforge.yaml`: the development line `build`,
the testing line `tests`, the review line `review`. It is written here as `claude-sonnet-5-5` and
`deepseek-chat`; **change these to models you have configured in Harnix**; a line left unwritten uses the
default model. The review line should differ from the development line (the same model reviewing what it
wrote is not a second pair of eyes); if they are the same it runs anyway, and the first station of solid and
major records a warning.

Where it says "you confirm" or "you approve" below, that is you: the person who confirms in Harnix is the
user, one confirmation passes that confirmation and one rejection rejects it. The `who: owner` written in the
pack's confirmation exits and the governance file's `review.separate` (whether an author may approve) are for
hosts that count votes by person; Harnix does not check who it is and does not count votes. For multi-person
approval, write `via: mcp` in the confirmation exit and approve in an external approval system.

## Walk through quick: add a small function to textkit

In the conversation, say: "Use xforge to make a change: add `truncate(text, n)` to textkit, truncating text to
n characters, title truncate, risk low". The main agent starts a run with
`flow_start {flow: "xforge", inputs: {title: "truncate", risk: "low"}}`; when you give no risk it first reads
the code according to the pack's triage skill to judge the risk and the affected area, then picks a path. You
can also start `xforge/quick` directly in the flow space, with the inputs `title` and `risk: low`.

| Station | Who does it | What you do |
|---|---|---|
| Proposal | The development line: writes `proposal.md`, uses the pack's commands to write the spec increment (`xspec`) and the interface increment (`xarch`), and incidentally divides the work packages (`xpkg plan`) | Approve "approve breaking change" when the increments contain an interface change that breaks compatibility; approve "impact widened" when more is touched than was declared at the start. If neither applies you are not asked |
| Implementation | One task per work package, which may change only the paths it declares | Nothing; on delivery the gate runs the verification the package registers and `.harnix/governance/verify.sh` |
| Verification | The development line writes `verification.md`: the conclusion and tests for each requirement | Look at the verification record and the changes, then **accept** (confirm this station) or reject |
| Archive | The pack's commands merge the increments into the baselines: `harnix/xforge/specs/`, `harnix/xforge/interfaces/` | Nothing; this change's artifacts are archived into `harnix/xforge/archive/<date-sequence>-truncate/` |

Quick changes the project directly (`workspace: project`). When a station did not pass, or you looked and think
it must be redone: **send it back** to that station or the one it suggests, stating the reason.

## Walk through solid: two-track development

Risk medium takes solid: "Use xforge to: add `truncate(text, n)` to textkit ... risk medium". Solid runs in
the run's own worktree, leaves your branch alone, and you decide afterwards whether to merge.

1. **Check the three lines**: no model is called; it writes out which model each of the three lines uses. If
   the verify menu has no `blackbox` entry it stops here (this project has one).
2. **Proposal**: as in quick, but without dividing work packages.
3. **Seal**: a command records a digest of every file on the spec side (the proposal and the two increments).
   You confirm "**spec side settled**": after that the two tracks each go their own way by it.
4. **Split into two tracks**: two child runs start from the same commit, each in its own worktree, unable to
   see each other. The development line designs and implements by the spec; the testing line, going only by
   the spec's WHEN / THEN and interface signatures, writes black-box tests in `tests_blackbox/`. The review
   line reviews the design of both tracks: findings are recorded one by one, the development line fixes them
   or states its disagreement, and the review line then verifies; if two rounds do not settle them it stops
   and waits for you.
5. **Merge them**: the two tracks merge back into the run's branch, and the gate runs the implementation
   against the black-box tests as the verify menu's `blackbox` says. For anything that did not pass, the
   session records it as a finding, states whether it thinks the fault is in the implementation, the tests or
   the spec, and suggests where to send it back. You confirm "**the two tracks match**", or send it back:
   sending back `fork` with only `build` (or `tests`) selected redoes just that track, sending back the whole
   station redoes both tracks; a fault on the spec side is sent back to the proposal.
6. **Verification**, **acceptance** (you confirm), **archive**: as in quick.
7. When the run ends, **merge the run's worktree** into your branch (or keep the branch, or discard).

Major adds one station on top of solid, **clarification**: the development line records questions that would
change the scope into a ledger, and only a person can answer them: you run a pack command
`xledger set questions <number> answered "<answer>"`. Harnix's entry point is the pack command on the flow
space's run page (`flow.command`, recorded as the user): a command is judged by who called it, and a call made
by the model does not count as a person's answer. After answering, have this station's gate judge again, then
confirm "scope settled". Major also reviews the spec side and the verification record.

## Layout

```
.harnix/                    the project directory (Harnix's; what goes into git is the following)
  governance/xforge.yaml    which baselines to open, review points, the models of the three lines, the verify menu work packages may choose from (and, in a host that counts votes by person, whether confirmation needs separation of duties); pinned when a run starts
  governance/constitution.yaml  the project's principles: the design station checks against them one by one, the review station answers them one by one
  governance/verify.sh      the project's verification: the implementation and verification stations' gates run it
harnix/                     the artifact directory (Harnix calls it harnix/ by default; if an application configures another, the following is inside that directory)
  xforge/specs/textkit.md   spec baseline (in git; only the archive writes it)
  xforge/interfaces/textkit.yaml  interface baseline (in git; only the archive writes it)
  xforge/archive/           the archive of each change (in git)
  runs/<run>/               the run's working directory (not in git)
src/  tests/                the code being changed, and the unit tests
tests_blackbox/             black-box tests (the verify menu's blackbox; the testing line of two-track development writes here)
```

This project is the same as the sample project the flow library's tests use
(`crates/flow/tests/fixtures/xforge-textkit/`, where the project directory is called `.proj` and the artifact
directory `xforge`); `tests/xforge-example.mjs` checks that the two agree: change one and you change the other.
