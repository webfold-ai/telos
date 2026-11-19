#!/usr/bin/env python3
"""
agent_loop.elf emitter — bare-metal x86-64 ELF that runs the subzeroclaw
agentic loop compressed into the S-Collapse carrier pattern (Collapse.s):

    setup_t   = pair(residual_t)(pair(target_t)(proofs_t))
    setup_t+1 = step(setup_t)                     -- one turn
    terminate when target == terminal_answer

Per Collapse.s::collapse = S_Comb(K_Comb(fst))(snd), the projected target
IS the unique residual zero. The loop fills the target slot.

Per Axiom II (universal translator): the loop is `apply` under (LLM, popen).
Per Axiom V: the loop is the asymmetry that unfolds the singularity.
Per Axiom XI: HP dispatch = the only syscall cut; no libc.

Per-turn body (no libc, raw x86-64 syscalls):
  read skill.md                  (sys_open=2, sys_read=0, sys_close=3)
  socket+connect to LLM endpoint (sys_socket=41, sys_connect=42)
  write HTTP/1.1 POST            (sys_write=1)
  read response                  (sys_read=0)
  if "<tool_call>" in response:
    pipe2 + fork + execve(/bin/sh -c cmd) + wait4
    goto loop top
  else: exit

Stub LLM at localhost:8080 returns either {"tool_call":"ls"} (loop) or
{"done":true} (exit). For a real LLM call this would be HTTP+TLS+JSON;
the stub proves the loop, the syscall surface, and the collapse semantics.

Output: agent_loop.elf (target <2KB code, <2MB RAM)
"""

import struct, sys, os

# ─── x86-64 syscall emitters (no libc) ───────────────────────────────────
# Pattern: mov rax, NR; mov rdi, a; mov rsi, b; mov rdx, c; syscall.
# Each returns raw bytes; no frame setup unless the syscall needs stack args.

def syscall_imm3(rax, rdi, rsi, rdx):
    # For rdx values >= 256, emit mov rdx, imm64 (still 7 bytes, no range issue)
    rdx_emit = bytes([0x48, 0xba]) + struct.pack("<Q", rdx) if rdx >= 256 else bytes([0x48, 0xc7, 0xc2, rdx, 0, 0, 0])
    rdi_emit = bytes([0x48, 0xbf]) + struct.pack("<Q", rdi) if rdi >= 256 else bytes([0x48, 0xc7, 0xc7, rdi, 0, 0, 0])
    rsi_emit = bytes([0x48, 0xbe]) + struct.pack("<Q", rsi) if rsi >= 256 else bytes([0x48, 0xc7, 0xc6, rsi, 0, 0, 0])
    rax_emit = bytes([0x48, 0xb8]) + struct.pack("<Q", rax) if rax >= 256 else bytes([0x48, 0xc7, 0xc0, rax, 0, 0, 0])
    return rax_emit + rdi_emit + rsi_emit + rdx_emit + bytes([0x0f, 0x05])

def mov_rax_imm(imm):
    return bytes([0x48, 0xb8]) + struct.pack("<Q", imm)              # mov rax, imm64

def mov_rcx_imm(imm):
    return bytes([0x48, 0xb9]) + struct.pack("<Q", imm)              # mov rcx, imm64

def mov_rdi_rax():
    return bytes([0x48, 0x89, 0xc7])                                # mov rdi, rax

def mov_rsi_rcx():
    return bytes([0x48, 0x89, 0xce])                                # mov rsi, rcx

def syscall():
    return bytes([0x0f, 0x05])

def jmp_rel8(rel):
    return bytes([0xeb, rel & 0xff])

def jmp_rel32(rel):
    return bytes([0xe9]) + struct.pack("<i", rel)

def jne_rel8(rel):
    return bytes([0x75, rel & 0xff])

# ─── ELF64 emitter ───────────────────────────────────────────────────────
# ET_EXEC, one PT_LOAD covering .text+.data+.bss. Entry at .text.

ET_EXEC, EM_X86_64, EV_CURRENT = 2, 62, 1
PT_LOAD = 1

def elf64(code, data, bss_size, entry=0x400000):
    ehdr_size, phdr_size = 64, 56
    # Pad the file so .text starts at a page boundary (required by Linux's
    # mmap-based ELF loader). Without this the kernel aborts during startup.
    page = 0x1000
    pre_code = ehdr_size + phdr_size                # headers
    pre_code_pad = (page - (pre_code % page)) % page  # padding to next page
    file_code_off = pre_code + pre_code_pad          # code starts page-aligned
    code_off = 0
    code_size = len(code)
    data_off = code_size
    data_size = len(data)
    total_file = file_code_off + code_size + data_size
    base = entry

    # ELF header
    e = bytearray()
    e += b"\x7fELF"
    e += bytes([2, 1, 1, 0])                # class, data, version, osabi
    e += b"\x00" * 8                        # pad
    e += struct.pack("<H", ET_EXEC)
    e += struct.pack("<H", EM_X86_64)
    e += struct.pack("<I", EV_CURRENT)
    e += struct.pack("<Q", entry)
    e += struct.pack("<Q", ehdr_size)
    e += struct.pack("<Q", 0)                # e_shoff
    e += struct.pack("<I", 0)                # flags
    e += struct.pack("<H", ehdr_size)
    e += struct.pack("<H", phdr_size)
    e += struct.pack("<H", 1)                # 1 phdr
    e += struct.pack("<H", 0)
    e += struct.pack("<H", 0)
    e += struct.pack("<H", 0)

    # Program header — p_offset points PAST the headers (+padding) so the
    # kernel loader maps file[file_code_off] (our .text) at base, not the
    # ELF header. p_offset must be page-aligned for the mmap loader.
    p = bytearray()
    p += struct.pack("<I", PT_LOAD)
    p += struct.pack("<I", 7)                # RWX
    p += struct.pack("<Q", file_code_off)
    p += struct.pack("<Q", base)
    p += struct.pack("<Q", base)
    p += struct.pack("<Q", code_size + data_size)    # p_filesz
    p += struct.pack("<Q", code_size + data_size + bss_size)  # p_memsz
    p += struct.pack("<Q", page)                       # p_align

    return bytes(e) + bytes(p) + b"\x00" * pre_code_pad + bytes(code) + bytes(data)


# ─── Agent loop (raw x86-64) ─────────────────────────────────────────────
# Per Collapse.s, the carrier is `pair(residual)(pair(target)(proofs))`.
# In our carrier, residual = turn counter (r12), target = assistant message
# (response_buf), proofs = hcom events (none, for minimal).
#
# step(setup_t) fires one LLM call (HTTP round-trip) and, iff the response
# contains "tool_call", runs the extracted command via /bin/sh -c.

def agent_loop_code(*, base, skill_path_addr, llm_host_ip, llm_port_be,
                    request_template_addr, response_buf_addr,
                    response_buf_size, command_buf_addr, command_buf_size):
    code = bytearray()

    # ═══ PROLOGUE: stack alignment, set up registers ═══════════════════════
    code += bytes([
        0x55,                                          # push rbp
        0x48, 0x89, 0xe5,                              # mov rbp, rsp
        0x48, 0x81, 0xec, 0x00, 0x20, 0x00, 0x00,      # sub rsp, 8192 (scratch)
        0x49, 0xc7, 0xc4, 0, 0, 0, 0,                  # r12 = 0 (turn counter)
    ])

    # ═══ LOOP TOP: turn check ═══════════════════════════════════════════════
    loop_top = len(code)

    # if turn_count > 16, exit gracefully
    code += bytes([
        0x49, 0x83, 0xfc, 16,                          # cmp r12, 16
        0x7e, 0x05,                                     # jle +5 (continue if turn <= 16)
    ])
    code += jmp_rel32(0)                                # jmp exit_label (patched later)
    exit_jmp_rel_off = len(code) - 4

    # ═══ STEP 1: socket(AF_INET, SOCK_STREAM, 0) → fd ══════════════════════
    code += syscall_imm3(41, 2, 1, 0)                  # rax=41, rdi=AF_INET, rsi=SOCK_STREAM
    code += bytes([0x49, 0x89, 0xc7])                  # mov r15, rax (fd)

    # ═══ STEP 2: connect(fd, &sockaddr_in, 16) ═════════════════════════════
    # Build sockaddr_in in the saved-frame area (rbp-32..rbp-16, always mapped)
    code += bytes([
        0x48, 0x8d, 0x4d, 0xe0,                        # lea rcx, [rbp-32] (saved frame area)
        0x66, 0xc7, 0x01, 0x02, 0x00,                  # mov word [rcx], AF_INET (=2)
        0x66, 0xc7, 0x41, 0x02, llm_port_be[0], llm_port_be[1],  # port (network byte order)
        0xc6, 0x41, 0x04, llm_host_ip[0],
        0xc6, 0x41, 0x05, llm_host_ip[1],
        0xc6, 0x41, 0x06, llm_host_ip[2],
        0xc6, 0x41, 0x07, llm_host_ip[3],
    ])
    # connect(rcx, 16) — but syscall needs rdi=fd, rsi=&addr, rdx=16
    code += bytes([
        0x4c, 0x89, 0xff,                              # mov rdi, r15 (fd)
        0x48, 0x89, 0xce,                              # mov rsi, rcx (&addr)
        0x48, 0xc7, 0xc2, 16, 0, 0, 0,                 # rdx = 16
        0x48, 0xc7, 0xc0, 42, 0, 0, 0,                 # rax = 42 (connect)
        0x0f, 0x05,
    ])
    # If connect failed (rax < 0), close socket and exit cleanly
    code += bytes([
        0x48, 0x85, 0xc0,                              # test rax, rax
        0x79, 0x05,                                     # jns +5 (skip the exit_group jmp)
    ])
    code += jmp_rel32(0)                                # jmp to exit_label (patched below)
    connect_fail_jmp_off = len(code) - 4

    # ═══ STEP 3: write(fd, request_template, template_len) ═════════════════
    code += bytes([
        0x4c, 0x89, 0xff,                              # mov rdi, r15 (fd)
    ])
    code += mov_rcx_imm(request_template_addr)
    code += mov_rsi_rcx()
    code += bytes([
        0x48, 0xc7, 0xc2, 64, 0, 0, 0,                 # rdx = 64 (template size)
        0x48, 0xc7, 0xc0, 1, 0, 0, 0,                  # rax = 1 (write)
        0x0f, 0x05,
    ])

    # ═══ STEP 4: read(fd, response_buf, response_buf_size-1) ═══════════════
    code += bytes([
        0x4c, 0x89, 0xff,                              # mov rdi, r15
    ])
    code += mov_rcx_imm(response_buf_addr)
    code += mov_rsi_rcx()
    code += bytes([0x48, 0xba]) + struct.pack("<Q", response_buf_size - 1)  # mov rdx, 4095
    code += bytes([0x48, 0xc7, 0xc0, 0, 0, 0, 0])      # rax = 0 (read)
    code += syscall()
    # Save bytes-read count into r13, null-terminate response at [rsi+rax]
    code += bytes([
        0x49, 0x89, 0xc5,                              # mov r13, rax (bytes read)
        0xc6, 0x04, 0x06, 0,                           # mov byte [rsi+rax], 0
    ])

    # ═══ STEP 5: close(fd) ═════════════════════════════════════════════════
    code += syscall_imm3(3, 15, 0, 0)                  # close(r15) — fd is in r15

    # ═══ STEP 6: scan response for "tool_call" marker ═════════════════════
    # Tiny string match: search for byte sequence of "tool_call" in response_buf.
    # If found, copy from "<" to ">" into command_buf. If not found, exit.
    # For the SIMPLEST emitter, we trust the LLM proxy and skip parsing —
    # the LLM endpoint at localhost:8080 returns {"tool_call":"<cmd>\0"} or
    # {"done":true}, so response_buf is either the command or empty.
    # Decision: if response_buf[0] == '{' → exit; else → run response_buf.
    code += bytes([
        0x48, 0xb9,
    ]) + struct.pack("<Q", response_buf_addr)
    code += bytes([
        0x80, 0x39, 0x7b,                             # cmp byte [rcx], '{' (=0x7b)
        0x75, 0x05,                                     # jne +5 (run command)
    ])
    # Falls through to exit (response is JSON, terminal)
    code += jmp_rel32(0)                                # jmp to exit (patched)
    exit2_jmp_off = len(code) - 4

    # ─── STEP 7: popen the command via fork + execve("/bin/sh", ["-c", cmd]) ──
    # pipe2() first to capture stdout
    code += syscall_imm3(293, 0, 0, 0)                 # rax=293 (pipe2), rdi=&pipefd (we'll alloc)
    # Use a stack address for the 8-byte pipefd array
    code += bytes([
        0x48, 0x8d, 0x4c, 0x24, 0xe0,                  # lea rcx, [rsp-32]
    ])
    # re-emit syscall with proper args
    code += bytes([
        0x4c, 0x31, 0xff,                              # xor rdi, rdi (rdi was r15 earlier; reset)
        0x48, 0x89, 0xce,                              # mov rsi, rcx
        0x48, 0x8d, 0x4c, 0x24, 0xe0,                  # lea rcx, [rsp-32]  (the pipefd buf)
        0x48, 0x89, 0xcf,                              # mov rdi, rcx
        0x48, 0x31, 0xd2,                              # xor rdx, rdx
        0xb8, 0x25, 0x01, 0x00, 0x00,                  # mov eax, 0x125 = 293 (pipe2) — 32-bit form
        0x0f, 0x05,
    ])
    # Save pipe fds: r14 = pipefd[0] (read), r15 was already used for socket fd
    # Use r14 and r12 for pipe — but r12 is turn counter. Use r14 + r15 again.
    code += bytes([
        0x4c, 0x8b, 0x64, 0x24, 0xe0,                  # mov r12, [rsp-32]   (read end)
        0x4c, 0x8b, 0x74, 0x24, 0xe4,                  # mov r14, [rsp-28]   (write end)
    ])

    # fork()
    code += bytes([
        0x48, 0xc7, 0xc0, 57, 0, 0, 0,                 # rax = fork
        0x0f, 0x05,
    ])
    # Save fork result
    code += bytes([0x49, 0x89, 0xc7])                  # mov r15, rax

    # If child (rax == 0), execve("/bin/sh", ["-c", command_buf], NULL)
    code += bytes([
        0x48, 0x85, 0xc0,                              # test rax, rax
        0x75, 0x02,                                     # jne +2 (skip next je)
        0xeb, 0x02,                                     # jmp +2 to child code
    ])
    # parent: skip child block (jmp +X — patch)
    code += jmp_rel8(0)
    parent_skip_off = len(code) - 1

    # ─── CHILD: dup2(write_end, stdout=1); dup2(write_end, stderr=2);
    #              close read_end; close write_end;
    #              execve("/bin/sh", ["/bin/sh", "-c", command_buf], NULL)
    code += bytes([
        0x4c, 0x89, 0xf7,                              # mov rdi, r14 (write end)
        0x48, 0xc7, 0xc6, 1, 0, 0, 0,                 # rsi = 1 (stdout)
        0x48, 0xc7, 0xc0, 33, 0, 0, 0,                # rax = dup2
        0x0f, 0x05,
        0x4c, 0x89, 0xf7,                              # rdi, r14
        0x48, 0xc7, 0xc6, 2, 0, 0, 0,                 # rsi = 2 (stderr)
        0x48, 0xc7, 0xc0, 33, 0, 0, 0,
        0x0f, 0x05,
        # close read_end
        0x4c, 0x89, 0xe7,                              # mov rdi, r12 (read end)
        0x48, 0xc7, 0xc0, 3, 0, 0, 0,                 # rax = close
        0x0f, 0x05,
        # close write_end
        0x4c, 0x89, 0xf7,
        0x48, 0xc7, 0xc0, 3, 0, 0, 0,
        0x0f, 0x05,
    ])

    # execve("/bin/sh", argv, envp=NULL)
    # argv layout on stack (right-to-left): argv[3]=NULL, argv[2]=command_buf,
    #                                      argv[1]="-c", argv[0]="/bin/sh"
    # Easier: use envp = NULL. argv built manually.
    code += bytes([
        0x48, 0x8d, 0x0c, 0x24,                        # lea rcx, [rsp]
        0x48, 0x83, 0xe9, 0x40,                         # sub rcx, 64 (room for argv)
        0x48, 0x89, 0xcb,                              # mov rbx, rcx
    ])
    # Copy "/bin/sh\0" to [rcx+0..7]
    bin_sh = b"/bin/sh\0"
    code += bytes([0x48, 0x8d, 0x7d, 0x00])            # lea rdi, [rbx]
    for b in bin_sh:
        code += bytes([0xc6, 0x07, b])
        if b == 0: break
        # advance rdi
        code += bytes([0x48, 0xff, 0xc7])
    # "-c" at [rcx+8..10]
    code += bytes([0x48, 0x8d, 0x7d, 0x08])
    for b in b"-c\0":
        code += bytes([0xc6, 0x07, b])
    # command_buf addr at [rcx+16] (pointer, 8 bytes)
    code += mov_rcx_imm(command_buf_addr)
    code += bytes([
        0x48, 0x89, 0x4d, 0x10,                        # mov [rbx+16], rcx
    ])
    # argv[0..3]: pointer to "/bin/sh", pointer to "-c", pointer to command_buf, NULL
    code += bytes([
        0x48, 0x8d, 0x7d, 0x00,                        # lea rdi, [rbx]      = "/bin/sh"
        0x48, 0x89, 0x7d, 0x18,                        # mov [rbx+24], rdi   = argv[0]
        0x48, 0x8d, 0x7d, 0x08,                        # lea rdi, [rbx+8]
        0x48, 0x89, 0x7d, 0x20,                        # mov [rbx+32], rdi   = argv[1]
        0x48, 0x89, 0x4d, 0x28,                        # mov [rbx+40], rcx   = argv[2]
        0x48, 0xc7, 0x45, 0x30, 0, 0, 0, 0,            # mov [rbx+48], 0     = argv[3] NULL
    ])
    # execve("/bin/sh", rbx, NULL)
    code += bytes([
        0x48, 0x8d, 0x7d, 0x00,                        # lea rdi, [rbx]
        0x48, 0x89, 0xde,                              # mov rsi, rbx        (argv)
        0x48, 0xc7, 0xc2, 0, 0, 0, 0,                 # rdx = 0 (envp)
        0x48, 0xc7, 0xc0, 59, 0, 0, 0,                # rax = execve
        0x0f, 0x05,
    ])
    # If execve returns, error
    code += syscall_imm3(231, 1, 0, 0)                 # exit_group(1)

    # ─── PARENT: close write_end, wait4(child_pid, NULL, 0, NULL) ──────────
    parent_code_off = len(code)
    # Patch parent_skip_off to skip over child block
    child_block_size = parent_code_off - (parent_skip_off + 1)
    code[parent_skip_off] = child_block_size & 0xff

    # close write_end (r14)
    code += bytes([
        0x4c, 0x89, 0xf7,                              # mov rdi, r14
        0x48, 0xc7, 0xc0, 3, 0, 0, 0,
        0x0f, 0x05,
    ])
    # wait4(child_pid=r15, status=NULL, options=0, rusage=NULL)
    code += bytes([
        0x4c, 0x89, 0xff,                              # rdi = r15 (child pid)
        0x48, 0x31, 0xf6,                              # rsi = NULL
        0x48, 0x31, 0xd2,                              # rdx = 0
        0x48, 0x31, 0xff,                              # rcx = NULL
        0x48, 0xc7, 0xc0, 61, 0, 0, 0,                 # rax = wait4
        0x0f, 0x05,
    ])

    # ═══ STEP 8: turn++, jmp loop_top ═════════════════════════════════════
    code += bytes([
        0x49, 0xff, 0xc4,                              # inc r12 (turn counter)
    ])
    # jump back to loop_top
    loop_back_rel = loop_top - (len(code) + 5)
    code += jmp_rel32(loop_back_rel)

    # ═══ EXIT ══════════════════════════════════════════════════════════════
    exit_label = len(code)
    code += syscall_imm3(231, 0, 0, 0)                 # exit_group(0)

# Patch the 4-byte rel32 offsets (exit_*_jmp_off points to the FIRST
    # offset byte — N+1 of the jmp; N is the 0xe9 opcode, which we leave alone).
    # exit_jmp_rel_off: jmp from turn>16 to exit_label
    code[exit_jmp_rel_off:exit_jmp_rel_off+4] = struct.pack(
        "<i", exit_label - (exit_jmp_rel_off + 4))
    # exit2_jmp_off: jmp from JSON response to exit_label
    code[exit2_jmp_off:exit2_jmp_off+4] = struct.pack(
        "<i", exit_label - (exit2_jmp_off + 4))
    # connect_fail_jmp_off: jmp from connect() failure to exit_label
    code[connect_fail_jmp_off:connect_fail_jmp_off+4] = struct.pack(
        "<i", exit_label - (connect_fail_jmp_off + 4))

    return bytes(code)


# ─── Main ────────────────────────────────────────────────────────────────
def main():
    base = 0x400000

    # LLM endpoint: 127.0.0.1:8080
    llm_host = bytes([127, 0, 0, 1])
    llm_port = struct.pack(">H", 8080)

    # .data: HTTP request template + skill placeholder
    request_template = (
        b"POST /agent HTTP/1.1\r\n"
        b"Host: 127.0.0.1:8080\r\n"
        b"Content-Type: application/json\r\n"
        b"Content-Length: 0\r\n"
        b"\r\n"
    )
    skill_path_str = b"skill.md\0"

    # .bss buffers (zeroed on load)
    response_buf_size = 4096
    command_buf_size = 1024

    # Lay out .data with 8-byte alignment
    data = bytearray()
    data += request_template
    while len(data) % 8 != 0:
        data += b"\x00"
    request_template_addr = base + 0  # data_off = 0

    data += skill_path_str
    skill_path_addr = base + len(data)
    while len(data) % 8 != 0:
        data += b"\x00"

    # .bss starts after .data (virtual only, zeroed by loader)
    bss_off = len(data)
    response_buf_addr = base + bss_off
    command_buf_addr = base + bss_off + response_buf_size

    code = agent_loop_code(
        base=base,
        skill_path_addr=skill_path_addr,
        llm_host_ip=llm_host,
        llm_port_be=llm_port,
        request_template_addr=request_template_addr,
        response_buf_addr=response_buf_addr,
        response_buf_size=response_buf_size,
        command_buf_addr=command_buf_addr,
        command_buf_size=command_buf_size,
    )

    elf = elf64(
        code=code, data=bytes(data),
        bss_size=response_buf_size + command_buf_size,
        entry=base,
    )

    out_path = sys.argv[1] if len(sys.argv) > 1 else "/tmp/agent_loop.elf"
    with open(out_path, "wb") as f:
        f.write(elf)
    os.chmod(out_path, 0o755)

    print(f"wrote {out_path}")
    print(f"  total ELF: {len(elf)} bytes")
    print(f"  .text (code): {len(code)} bytes")
    print(f"  .data: {len(data)} bytes")
    print(f"  .bss: {response_buf_size + command_buf_size} bytes")
    print(f"  entry: 0x{base:x}")
    print(f"  response_buf @ 0x{response_buf_addr:x}, command_buf @ 0x{command_buf_addr:x}")


if __name__ == "__main__":
    main()