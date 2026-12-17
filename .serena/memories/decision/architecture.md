# Architecture: the decided shape, in five views

Read when: you need the whole picture before changing a crate boundary, a fact, a
gate surface or how evidence is written. Each view points at the decision record
that owns its reasons. Nothing here is a reason.

How to read the diagrams: a solid box or arrow existed in the tree on
2026-12-17. A dashed one is decided and not built.

## 1. Crates

One public entry-point crate and the crates cut beneath it
(`mem:decision/crate-layout`). Every crate also depends on `workspace-hack`;
those edges are left out. The rule `crate reach wrong` gates the edges.

```mermaid
flowchart TD
    batten["batten<br/>the public entry point<br/>81% of the lines"]
    core["batten-core<br/>git, lease, shell"]
    base["batten-base<br/>fetch, codemod, graphs"]
    facts["batten-facts<br/>facts, unit store"]
    fsio["batten-fsio<br/>stream runtime, durable writes"]
    stream["batten-stream<br/>the one pump"]
    ambient["batten-ambient<br/>spawn, env, clock, threads<br/>own lint tables"]
    codemods["batten-codemods<br/>recipes"]
    hack["workspace-hack<br/>every crate depends on it"]

    batten --> core
    batten --> base
    batten --> facts
    batten --> fsio
    batten --> stream
    batten --> ambient
    core --> base
    core --> facts
    core --> fsio
    core --> stream
    core --> ambient
    base --> facts
    base --> fsio
    base --> ambient
    facts --> fsio
    facts --> ambient
    codemods --> ambient
```

## 2. Facts and evidence

Streams are the leaves. A fact derives from streams, from other facts, or from
both, and resolves only when a consumer reaches it
(`mem:decision/fact-graph`, `mem:decision/stream-io`). A receipt is the evidence
of one fact (`mem:decision/evidence`).

```mermaid
flowchart LR
    subgraph streams["Streams"]
        file["file"]
        pipe["a child's output"]
        body["response body"]
    end
    subgraph graph_["Fact graph"]
        f1["fact from streams"]
        f2["fact from facts"]
        f3["fact from both"]
    end
    store[("unit store<br/>one record shape")]
    subgraph gates["Gate surfaces"]
        hook["hook call"]
        commit["commit-time gate"]
        check["check"]
        step["step"]
        land["landing"]
    end

    file --> f1
    pipe --> f1
    f1 --> f2
    body --> f3
    f1 --> f3
    f2 -. "evidence" .-> store
    f3 -. "evidence" .-> store
    store -. "held: no recompute" .-> f2
    f2 -.-> hook
    f2 -.-> commit
    f3 -.-> check
    f3 -.-> step
    f3 -.-> land

    classDef todo stroke-dasharray: 5 5
    class f2,f3 todo
```

Built today: the closed list of facts, their cost and surface classes, and the
store. Not built: declared inputs, one node per fact, and one route for every
surface. Today the hook, the tree rules and the step keys each acquire facts
their own way.

## 3. Drains

Crash-only, in tiers (`mem:decision/crash-only-drains`). Decided, not built.

```mermaid
sequenceDiagram
    participant T as Tool
    participant S as Spool file
    participant R as Recorder
    participant L as Local store
    participant O as Off-box copy

    Note over T: started first, before anything of Batten's
    T->>S: result stream
    R-->>S: tails, never between the tool and its output
    loop local drain window (bounded)
        R->>L: batch of finished units and the stream offset, one durable commit
    end
    loop off-box drain window (bounded)
        L->>O: rows not yet exported
    end
    T->>S: exits
    Note over R,O: completion waits only for the flush
    R->>L: flush
    L->>O: flush
```

A kill at any point loses at most one local window of finished units. Recovery
reads the spool from the committed offset and runs nothing again.

## 4. Subsystems and what each stands on

The verdicts are the 2026-12-17 research run's; its evidence is on CLOUD-3152.
"Not judged" means the run had not reached it.

```mermaid
flowchart LR
    subgraph keep["Keep"]
        s1["Policy engine<br/>regorus, vendored"]
        s3["Hook decisions<br/>nothing adopted"]
        s8["Forge and HTTP<br/>hyper, cyper-core, rustls"]
        s11["Process supervision<br/>rustix, nix, signal-hook, sysinfo"]
        s13["Mutation<br/>cargo-mutants, cargo-llvm-cov"]
        s15["Codemod, symbols, module graph<br/>ra_ap_syntax, syn"]
        s16["Release, supply chain, attribution<br/>release-plz, cargo-dist, syft, cargo-deny"]
        s7["Git and push lease<br/>gix"]
        s14["Performance measurement<br/>hyperfine"]
        s17["Token counting<br/>tiktoken-rs, bpe-openai"]
    end
    subgraph harvest["Harvest a mechanism"]
        s10["Stores and capture<br/>redb"]
        b1["Fact runtime<br/>nothing adopted"]
    end
    subgraph build["Build as step-row data"]
        b2["Recording a tool's results"]
        b3["Telling a tool what to run"]
    end
    subgraph open["Undecided or not judged"]
        s9["Tool-service client<br/>hyper"]
        s2["Rules and lint<br/>regex, ignore, globset"]
        s4["Shell classification<br/>rable"]
        s5["Config and trust<br/>toml_edit, schemars, jsonschema"]
        s6["Engine pin and provisioning<br/>mise, cargo-dist"]
        s18["Board and admission gates"]
    end
```

## 5. A change's path through the gates

Every gate reads the same facts and the same evidence. Landing is one consumer
among them (`mem:decision/evidence`).

```mermaid
flowchart LR
    call["agent tool call"] --> hook["hook decision"]
    hook --> edit["edit"]
    edit --> commit["commit-time gates"]
    commit --> steps["steps<br/>verify"]
    steps --> lap["lap"]
    lap --> main["main, by fast-forward"]

    ev[("facts and evidence")]
    hook -.- ev
    commit -.- ev
    steps -.- ev
    lap -.- ev
```
