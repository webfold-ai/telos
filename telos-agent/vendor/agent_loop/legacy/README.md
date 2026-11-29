# agent-loop

The SubZeroClaw agentic loop, compressed into the S-collapse carrier and emitted
as a bare-metal x86-64 ELF. No libc. Raw syscalls only.

    setup_t   = pair(residual_t)(pair(target_t)(proofs_t))
    setup_t+1 = step(setup_t)                    -- one turn
    terminate when target == terminal_answer

Per `Collapse.s::collapse = S_Comb(K_Comb(fst))(snd)`, the projected target *is*
the unique residual zero, and the loop fills the target slot. Axiom II makes the
loop `apply` under `(LLM, popen)`; Axiom V makes it the asymmetry that unfolds
the singularity; Axiom XI makes HP dispatch the only syscall cut.

## What is here

| File | What it is |
| --- | --- |
| `Agent_loop.s` | The loop as an S-collapse carrier, in the sanguine `.s` dialect |
| `agent_loop_elf_emitter.py` | Emits `agent_loop.elf` — writes the ELF bytes directly |
| `agent_loop.elf` | The emitted binary, 4,859 bytes |
| `bench/` | Benchmark runs and judge results (see below) |

One turn, in raw syscalls:

    read skill.md                    sys_open=2, sys_read=0, sys_close=3
    socket + connect to the LLM      sys_socket=41, sys_connect=42
    write HTTP/1.1 POST              sys_write=1
    read the response                sys_read=0
    if "<tool_call>" in response:    pipe2 + fork + execve(/bin/sh -c) + wait4
                                     goto loop top
    else:                            exit

## Benchmarks

`bench/` holds runs against GAIA, MemoryArena, AgentBench and EverMemBench. The
implementation under test is the **memoryfold streaming binary**, so these
measure memoryfold through the loop rather than the loop alone.

`bench/LLM_JUDGE_RESULTS.json` records 2 real judge runs and 8 substring-fallback
runs. It carries its own activation proof: each judged run was repeated with an
invalid key, and `elapsed_s` drops to 0.0 when the key is rejected — so a nonzero
elapsed time is evidence the judge actually ran rather than silently falling back.
The judge is `meta-llama/llama-3.3-70b-instruct` via OpenRouter.

## Provenance

`Agent_loop.s` names its own home as `src/apps/Agent_loop.s`. That directory is
the sanguine corpus — `3SAT_Collapse.s`, `Energy_V2G.s`, `Jupyter_Kernel.s` and
the rest — which this file was separated from. The corpus itself lives elsewhere;
this repo holds the loop and the evidence it produced.

This is **not** the syndesi agent loop. That one is Rust, and it lives in
`Webfold/syndesi` as `src/agent.rs` and `src/loop_`.
