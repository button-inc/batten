---
batten:
  governs:
    types: [rego]
---

# Policy commands: read the argv the engine already parsed

**There is one parser, and a module must not grow a second** — no `split` of
the command line, in Rego or in Rust. A second parser is a second authority
that disagrees with the one `shape` and `pipeline` rows are decided by.
`batten policy test` fails a mediated-call module whose every `test_` rule
passes a bare command, so write a compound-command case (`cd x && …`).

**Anchor a program on `programs`, never on `command` and never on a segment's
first word.** `command` is the line as written, so its first word misses
`cd /tmp && git push`. `segment.words[0]` misses six constructs that occupy
that position — `( … )`, `time`, `!`, `{ …; }`, `command`, `if … then … fi` —
each of which still runs the program.

```rego
some program in input.call.programs
program.name == "git"
program.subcommand == "push"
```

Never `"push" in program.arguments` (it fires on `git commit -m push`), and never
parse global options in Rego: read `global-options`.

**`programs` is one entry per segment**, carrying the EFFECTIVE program after
wrappers, environment assignments and the mediator's own spellings, `name`,
`arguments` (what that program was handed, redirections excluded) and
`mediated`. `git`, `gh` and `mise` carry `subcommand` and `global-options`;
`batten` carries its verb as `subcommand` and the next as `nested`. It is
RECURSIVE: the engine follows a shell's `-c` script, `eval`, `exec`, the binary
`cargo run` starts, the argv after `--` in `batten step run`, `find -exec`,
`watch` and `env -S`; inner entries carry `via`, `unread` (the text would not
parse) and `receipted`. `task-programs` and `step-programs` follow `mise run`
into task bodies from the task receipt. Never re-derive any of these.

**`segments` is the span's structure**: `words`, `redirects`, `raw`,
`terminator` (`&&`, `;`, `||`, `|`, `&` or `null`), `input-redirect` and
`construct` (`{kind, role}` inside a control-flow node — compare
`segment.construct.kind == "until"`, never by hunting for the word). A command
inside `$(…)`, `<(…)`, a subshell or a compound body is a segment. Heredoc
bodies are dropped. A newline joins one segment; `lines` and `hook::per_line`
resolve each constituent command, and a module must not split lines itself.
`segments` is `null` where the command would not parse: never read that as a
clean command.

**Pick the spelling by which way an absent key must resolve.** Inside a refusal,
`x == false` is right (undefined does not hold, so a missing field allows); `not
x` holds on undefined and denies everything. Inside an exemption the same
spelling exempts everything. Write a case that omits the key.

**A parse is necessary, not sufficient.** `eval "$CMD"`, `bash -c "$VAR"` and
anything assembled at runtime parse cleanly into a command whose second word is
an expansion; they read as an ordinary allowed command, not could-not-look.
Refusing them is a predicate of its own (an interpreter whose operand is not a
literal), which the parse now makes writable.
