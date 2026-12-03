# RFC 0007: Share read-only program pages between processes

| | |
|---|---|
| Status | Draft |
| Created | 2026-11-28 |
| Related | [#853](https://github.com/redox-rpi/redox-rpi/issues/853) (analysis), [#852](https://github.com/redox-rpi/redox-rpi/issues/852) (per-process floor, closed), [#799](https://github.com/redox-rpi/redox-rpi/issues/799) (memory per process), [#795](https://github.com/redox-rpi/redox-rpi/issues/795) (resident memory in `ps`), [#815](https://github.com/redox-rpi/redox-rpi/issues/815) (uutils multicall), PR [#153](https://github.com/redox-rpi/redox-rpi/pull/153) (aarch64 cache maintenance) |
| Releases | v0.9.0 or later, after the decision |

## Summary

On Redox today, every process holds its own copy of the code it runs. The
loader reads the code of each program and library into private memory, so
two `ion` shells hold two copies of `ion` and two of `libc.so`. On a Pi Zero
2 W (512 MB) this costs more memory than anything else per process.

This RFC proposes that the loader **maps** the read-only segments from the
file instead of copying them. Redox already has most of what that needs:
redoxfs keeps one buffer per mapped file and lends the same pages to every
process that maps it. The work is mostly in relibc (`ld.so` and exec), and
it needs the aarch64 cache fix of PR #153 first.

## Motivation

Measured in QEMU raspi3b with kernel 0066 (#816), which shows resident
memory in `ps`:

| Program | File R-X | File RW | `ps` PRIVATE |
|---|---|---|---|
| `libc.so` (= `ld.so`) | 2.27 MB | 1.05 MB (+ bss) | part of every dynamic process |
| `ion` (dynamic) | 2.38 MB | 0.08 MB | 6.18 MB |
| `ion` (static, experiment `static-userland`) | | | 2.95 MB |
| `login` (dynamic / static) | | | 4.42 / 1.20 MB |
| `coreutils` (uutils multicall, e.g. `sleep`) | 10.35 MB | 0.47 MB | about 11–13 MB per running tool |

- Every dynamic process pays about 3.2 MB for its private copy of
  `libc.so` (#799, lever A).
- Every process also pays the full size of its own program code, once per
  instance: 10 MB for each running uutils tool, 2.4 MB for each shell.
- Linux shares both: all processes that run the same file use the same
  page frames for its code. Only pages a process writes become private.

Static linking (lever A) removes the `libc.so` copy for a few small
programs, but not the copy of the program itself, and it does not scale to
large programs (COSMIC apps, Orbital apps) or to libraries other than
relibc.

## Today

### How a program is loaded

1. **exec** (`redox-rt/src/proc.rs`, `fexec_impl`) creates the new address
   space, allocates anonymous memory for each `PT_LOAD` segment and reads
   the file into it with `pread`. The code has the note
   `TODO: Attempt to mmap with MAP_PRIVATE directly from the image file instead.`
2. **ld.so** (`src/ld_so/dso.rs`, `mmap_and_copy`) does the same for each
   shared library:
   - It maps the whole file once, read-only, as a temporary buffer.
   - It allocates anonymous memory for the library's address range and
     copies each `PT_LOAD` segment into it. Then it relocates.
   - The main program is not copied a second time; ld.so uses what exec
     mapped (upstream "Use Kernel mapped binaries", and our relibc 0017).
3. Our **relibc 0002** replaces the temporary `mmap` of step 2 with
   `pread` into anonymous memory. It was a workaround for corrupted file
   contents on the Pi (below). It does not change sharing: upstream copies
   the segments either way.

So no page of program code is shared today, with or without 0002.

### What redoxfs and the kernel already do

- **redoxfs `fmap`** (`src/mount/redox/resource.rs`): for each file that
  is mapped, redoxfs keeps one buffer (`FileMmapInfo`). It reads each
  requested range from disk once and counts its users. A second process
  that maps the same range gets the same pages (`rc += 1`). When the last
  user unmaps it and no handle is open, the buffer is released.
- **Kernel**: a file mapping lends those pages to the process
  (`Provider::FmapBorrowed`). A write to a page of a private mapping copies
  it first (our kernel 0061, in main), so `MAP_PRIVATE` behaves as on
  Linux.
- **Remote mapping**: exec can already map a file into the new address
  space (`mmap_remote` with a file descriptor, `ADDRSPACE_OP_MMAP`).

So redoxfs acts as a page cache for files while they are mapped. The only
missing piece is a loader that uses it.

### Segment layout

The binaries we build allow mapping: each `PT_LOAD` has a file offset and
address that agree modulo the page size (`p_align` 0x10000). Examples:
`libc.so` R-X at offset 0, RW at 0x22b528 → 0x23b528; `ion` and
`coreutils` the same pattern. There is no `PT_GNU_RELRO`, so relocated
read-only data sits in the RW segment.

### The aarch64 file mapping question

In October 2026, programs on the Pi failed at random. One symptom was
wrong contents in the buffer ld.so had mapped from redoxfs, so relibc 0002
stopped using `mmap` there. The hunt
([debugging-random-crashes.md](../debugging-random-crashes.md)) then
found two causes that explain that symptom without a file mapping bug:

- The signal entry swapped registers x1 and x2 (relibc 0004, fixed). Any
  signal during a copy could corrupt a pointer or a length.
- Nothing on aarch64 cleaned the data cache and invalidated the
  instruction cache when code was written into memory and then run (PR
  #153, kernel 0010/0011, still open). Pages that redoxfs fills and the
  kernel lends as executable need exactly this.

The page says to drop 0002 "if file mappings turn out fine". That test was
never run. A file mapping bug on aarch64 is therefore not proven, but not
ruled out either. Step 1 below runs the test.

## Upstream

- Kernel issue [#184](https://gitlab.redox-os.org/redox-os/kernel/-/issues/184)
  (open): `fmap` is slow because redoxfs reads the whole range when it is
  mapped (7 s for a 260 MB `cc1`). This is about speed, not sharing.
- Kernel issue [#149](https://gitlab.redox-os.org/redox-os/kernel/-/issues/149)
  (open): sharing intermediate page tables, for large scheme buffers and
  cheaper fork.
- redox-rt exec has the `TODO` quoted above.
- No upstream issue or branch for loading code by mapping it was found
  (GitLab search, 2026-11-28).

## Measurements (#852, #853)

Measured in QEMU raspi3b, 40 s after login, with the experiment
`mem-grants` (PR [#856](https://github.com/redox-rpi/redox-rpi/pull/856)):
`/scheme/sys/grants` lists each grant of each process with its pages in
memory. Image: main plus #823 (userutils, ion, timesync and devshd static),
network boot, 36 user address spaces.

| Block | In memory | Shareable by this RFC |
|---|---|---|
| Program code, copied per process | 32.7 MB | only the duplicates |
| Writable data, heaps and buffers | 40.9 MB | no |
| Main stacks | 1.1 MB | no |

- **Code:** only `login`, `getty` and `zerod` run twice in this headless
  image: about 3.5 MB would be saved. Most code belongs to programs that
  run once. The gain grows with every further instance: shells, uutils
  tools (10 MB each), desktop apps.
- **libc.so:** after #823 only short-lived tools are dynamic. Each dynamic
  process holds 2164 kB of `libc.so` code (shareable) and 1092 kB of its
  writable segment. That segment is almost all `.data.rel.ro` (1.07 MB,
  about 30,000 relative relocations: vtables, `&str`, panic locations).
  ld.so writes every page of it, so it stays private even with options B
  and C. Only a fixed load address per library would avoid that.
- **Writable data, the biggest block:** redoxfs 29.4 MB (one grant of
  28.9 MB, the disk cache and its buffers, #807), fbbootlogd 3.1 MB,
  vesad 1.3 MB, fbcond 1.3 MB (frame and shadow buffers), netstack
  0.9 MB. Every other process holds under 0.5 MB. None of this is shared
  code; it belongs to the owners of those programs.
- **Per process:** a small static program holds about 0.56 MB: its code
  copy (about 0.43 MB), 70 kB of data, TLS, heap and stack, and its 64 kB
  kernel stack. Stack, TLS and heap are already lazy (#852).

## Checked against the code (#853)

- **redoxfs `fmap`** (`resource.rs`, redoxfs `db847d8`): as described
  above. One `FileMmapInfo` per node; a further mapping of a range already
  there only raises its `rc`, so all processes get the same pages.
- **Kernel:** a file mapping borrows the frames of redoxfs's buffer
  (`Grant::borrow`, `Provider::FmapBorrowed`, frames counted in
  `PageInfo`). `fmap` without `MAP_LAZY` reads the whole range at map
  time. For a text segment that is the same I/O as today's `pread`.
- **Remote mapping** for exec (`mmap_remote` with a file descriptor) is
  there. The exec `TODO` is unchanged.
- **PR #153** (aarch64 cache maintenance, kernel 0010/0011) is still open.
  Step 1 needs it.

Found in this check:

1. **Buffers are not freed after use.** When the last user unmaps a file,
   redoxfs frees its buffer only if the file changed since it was mapped
   (`stale()`). An unchanged file's buffer stays in redoxfs's memory. With
   B and C, the code of every program ever started would stay there: a
   page cache without eviction (the code says
   `TODO: stale by duration/memory pressure`). B and C need an eviction
   rule first, for example freeing a buffer once no process maps it.
2. **A file rewritten in place can give old pages.** A write raises the
   buffer's version. A later mapping of a range that is already there takes
   the old pages and only sets the new version; nothing reads the file
   again. Packages are safe: pkgar writes a temporary file and renames it,
   which gives a new node and a new buffer. Tools that overwrite a binary
   in place (`cp` onto it, a compiler writing its output) would start the
   old code. This must read the range again when its version is old.

## Options

| Option | What | Saves | Cost | Risk |
|---|---|---|---|---|
| A. Static linking | `static-userland` (#799): userutils and ion without `DYNAMIC_INIT` | 3.2 MB per process for the programs chosen | two recipe overrides; 2–3 MB more on the card | low; done and measured |
| B. ld.so maps libraries | `mmap_and_copy` maps each `PT_LOAD` from the file with `MAP_PRIVATE \| MAP_FIXED`; only bss stays anonymous; relocation writes copy pages on demand | about 2.2 MB per dynamic process (the R-X part of `libc.so`), more for each further library | relibc change of about 100–150 lines; needs #153 | aarch64 file mapping (step 1) |
| C. exec maps the program | `fexec_impl` maps each segment with `mmap_remote` and the image file, as its `TODO` says | the program's R-X size per further instance: 10 MB per uutils tool, 2.4 MB per shell | relibc (redox-rt) change of about 50 lines | same as B |
| D. RELRO | link with `-z relro` and map relocated data read-only after relocation | nothing directly; makes the RW part smaller to copy and safer | linker flags in the cookbook | low |
| E. Lazy `fmap` in redoxfs | read pages on first touch instead of at map time (kernel #184) | start time of large programs; memory for parts never run | kernel and redoxfs, a new page-fault path into a scheme | upstream design question |
| F. Kernel page cache | file pages owned by the kernel, as on Linux | everything, also reads without mapping | large; redoxfs is a user-space driver | out of scope |

B and C share the same machinery and together give most of the gain:
everything except the pages a process writes. A remains useful where it
is cheap, and can be reverted per program once B and C work. E and F are
upstream's to decide.

## Proposal

1. **Prove file mappings on aarch64.** With PR #153 in the image, drop
   relibc 0002 and run the old crash loop on the Pi 3B+ (300 starts of
   `pwd`, `ls /`, `sha256sum`, as in the 2026-10 runs), plus
   `icachetest` as in Pi test 162. Pass: no crash, no wrong output.
2. **Option B as an experiment `ldso-map`.** `mmap_and_copy` maps the
   segments from the file descriptor; if a mapping fails, it falls back to
   the copy. Measure with `/scheme/sys/memory` and `ps`: two shells, ten
   `sleep` processes.
3. **Option C in the same experiment** for exec.
4. **Pi test and default.** The regression set, the crash loop, a desktop
   session on the Zero 2 W. Then the experiment becomes default, and
   lever A is kept only where it still pays.
5. **Upstream.** B and C are generic (RFC 0005): patches for relibc and
   redox-rt, and an issue that links #184 and the exec `TODO`.

## Not in this RFC

- A page cache for file reads that are not mappings (option F).
- Sharing writable data. Pages a process writes stay private.
- Swap and memory compression.

## Open questions

1. Does redoxfs keep a buffer for a file while it is mapped, also after
   the file is replaced on disk (package update)? **Answer (#853):** yes.
   A package update renames a new file into place, so running programs
   keep the old node's pages and a new start maps the new node. An
   in-place write is the problem case (finding 2 above).
2. redoxfs grows a file's buffer with `mremap` when a later mapping
   reaches further. Do pages already lent to processes stay valid?
   **Likely yes (#853):** borrowers hold references to the frames, not to
   redoxfs's addresses. Step 2 tests it: map a small range, then a larger
   one from a second process, and compare.
3. Should step 2 change `libc.so` to `-z relro` (option D) at the same
   time, or later?
4. Who counts the pages redoxfs holds for mappings: redoxfs, or the
   processes? With 0066 they show as SHARED in each process and as private
   memory of redoxfs.
5. Eviction: when does redoxfs free a buffer nobody maps (finding 1)?
   Free it at once (each start reads the file again), or keep a bounded
   number of them (a small page cache)?

## Steps

| Step | Content | Depends on |
|---|---|---|
| 1 | Pi test: no relibc 0002, with #153; crash loop and `icachetest` | PR #153 |
| 1b | redoxfs: free unused buffers (eviction) and read a range again when its version is old | — |
| 2 | Experiment `ldso-map`: ld.so maps library segments; QEMU measurement with `mem-grants` | steps 1, 1b |
| 3 | exec maps program segments (`mmap_remote`) | step 2 |
| 4 | Pi tests (regression set, crash loop, Zero 2 W desktop); default | step 3 |
| 5 | Upstream patches and issue | step 4 |
