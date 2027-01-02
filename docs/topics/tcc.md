# Native C compilers (TinyCC, cproc + QBE)

TinyCC (`tcc`) is a C compiler that runs on Redox on the Pi itself. It is
small (about 390 KB), compiles and links in one step, and `tcc -run` runs a
C file without writing a binary. Requirement:
[REQ-TCC-1 #507](https://github.com/redox-rpi/redox-rpi/issues/507).
A second compiler that optimises, cproc + QBE, exists as an experiment
([below](#cproc--qbe)).

The same TinyCC fork also has a VideoCore IV backend for the open Pi
firmware; that part is described in
[redox-rpi/tinycc README-vc4.md](https://github.com/redox-rpi/tinycc/blob/main/README-vc4.md),
not here.

## Getting it

`tcc` is only in the redox-rpi package repository, the GitHub release of
[redox-rpi/pkg](https://github.com/redox-rpi/pkg), not upstream. Images
built since [#1746](https://github.com/redox-rpi/redox-rpi/issues/1746)
name it in `/etc/pkg.d` already. An older image whose `/etc/pkg.d` has no
`flat` line for it needs that line first:

```
echo "flat https://github.com/redox-rpi/pkg/releases/download/v0.10.0" > /etc/pkg.d/30_flat
pkg update
```

The `flat` line needs our patched `pkg`; see
[Flat repository](../packages.md#flat-repository-github-release) and, for a
plain build, [An image you built yourself](../packages.md#an-image-you-built-yourself).
Then:

```
pkg install tcc
pkg install tcc-bench
```

- `tcc`: the compiler, `libtcc1.a`, its headers in `/usr/lib/tcc/include`,
  and the patched sources with their `config.h` in `/usr/src/tinycc`
  (for self-hosting). About 3.8 MB, 2.6 MB of it the sources.
- `tcc-bench` (optional): test sources in `/usr/share/tcc-tests/`, the
  same benchmark built by gcc -O2 (`bench-gcc`) for comparison, `timeit`
  (wall time of a command; Ion has no `time`), and `run.ion`, which runs
  all checks: `ion /usr/share/tcc-tests/run.ion` ends with
  `TCC-TEST done`.

relibc's headers, crt files, `libc.so` and `ld.so.1` are part of every
image, so nothing else is needed.

## What works

- `tcc -o hello hello.c`: dynamic programs. Hello World compiles in about
  0.1 s on a Pi 3B+.
- `tcc -run hello.c`: compile and run in one step, about 0.13 s.
- C files as scripts: a file that starts with `#!/usr/bin/tcc -run`, made
  executable with `chmod +x`, runs directly (`./hallo.c a b`), from Ion and
  through `execvp`. It gets its arguments (`argv[0]` is the path it was
  started with) and stdin, and its exit code is the program's. Options
  after `-run` in the shebang reach tcc (`-run -DANSWER=42`). Example:
  `/usr/share/tcc-tests/hallo.c`.
- Self-hosting: tcc compiles `/usr/src/tinycc/tcc.c` (77,000 lines with
  headers) in under a second on the Pi, and the new `tcc2` works.

Speed on a Pi 3B+ (benchmark in `tcc-bench`):

| | Result |
|---|---|
| Compile speed | 55,000 to 110,000 lines per second |
| Code speed, calls (fib) | 3.3× slower than gcc -O2 |
| Code speed, memory loops (sieve) | 1.3× slower |
| Code speed, floating point (mandelbrot) | 3.3× slower |
| Benchmark total | 1.4× slower |

tcc is a quick edit-compile-run compiler; it hardly optimises and keeps
much on the stack. Code that must be fast is built with rustc/LLVM or gcc
on the build host.

## What does not work

- **Static linking:** `tcc -static` fails. relibc's `libc.a` uses TLS
  descriptor relocations (`R_AARCH64_TLSDESC_*`), which tcc's linker does
  not know. Ways out: TLSDESC support in tcc's arm64 linker, or a relibc
  `libc.a` built with traditional TLS (`-mtls-dialect=trad`). cproc + QBE
  can link statically.
- Quotes in shebang options are removed: `-DX="text"` defines `X` as
  `text`, not as a string.
- `long double` has double precision only; `_Complex` is not supported.
- The `tcc` check of the regression set sometimes fails on the Pi and
  passes on the next run with the same image; cause unknown
  ([#611](https://github.com/redox-rpi/redox-rpi/issues/611)).
- relibc gaps that tcc works around (not fixed in relibc):
  - `environ` is declared in no header;
  - `stdint.h` is gcc's `stdint-gcc.h`, which needs gcc's predefined type
    macros;
  - `bits/null.h` redefines `NULL` after tcc's `stddef.h` (warning only).

## How it is built

Experiment [`tcc`](../../patches/experiments/tcc/README.md)
([#247](https://github.com/redox-rpi/redox-rpi/issues/247),
[#293](https://github.com/redox-rpi/redox-rpi/issues/293)): packages `tcc`
and `tcc-bench` (`tools/tcc-bench`).

- The recipe `recipes/wip/dev/lang/tcc` replaces upstream Redox' stub. It
  takes TinyCC `mob` (arm64 backend) at a pinned revision and
  cross-compiles it with the Redox gcc (`--cpu=arm64 --targetos=Linux`,
  ELF like Linux). Search paths `/usr/lib/tcc/include:/usr/include` and
  `/usr/lib/tcc:/usr/lib`, crt files in `/usr/lib`, ELF interpreter
  `/lib/ld.so.1`.
- `c2str.exe` runs on the build host, so the recipe builds it with the
  host `cc` first; `libtcc1.a` is built by the cross gcc, since the new tcc
  cannot run on the build host. The recipe unsets `MAKEFLAGS`: the image
  build's `ARCH=aarch64` would replace tinycc's `ARCH=arm64`.
- Patches to TinyCC:
  - `0001` the Redox tcc defines `__redox__`, not `__linux__` (relibc's
    headers pick Redox values on `__redox__`);
  - `0002` `environ` declared in `tccrun.c`;
  - `0003` `__clear_cache` for arm64 when gcc builds `libtcc1.a`;
  - `0004` gcc's integer type macros for relibc's `stdint.h`; `wchar_t` is
    `unsigned int` as with gcc;
  - `0005` `-undef` predefines only the standard macros (for cproc, which
    preprocesses with tcc).
- **x18:** relibc's aarch64 signal entry clobbers x18
  ([#127](https://github.com/redox-rpi/redox-rpi/issues/127)). tcc's arm64
  backend never allocates x18 (`arm64-gen.c` keeps it out of `RC_INT`), so
  its code is safe without a patch. tcc and `libtcc1.a` are built with
  `-ffixed-x18`; only libgcc's `__multf3`/`__divtf3`, linked from the
  toolchain, still use x18, as in every gcc-built program.

## cproc + QBE

[QBE](https://c9x.me/compile/) is a small compiler backend (about 10,000
lines) with an arm64 backend; [cproc](https://sr.ht/~mcf/cproc/) is a C11
front end for it. Together they aim at about 70 % of the speed of a big
optimising compiler with about 10 % of its code.

State: experiment
[`cproc-qbe`](../../patches/experiments/cproc-qbe/README.md)
([#327](https://github.com/redox-rpi/redox-rpi/issues/327)), built after
`tcc` (`--experiment tcc --experiment cproc-qbe`). It runs on the Pi
3B+; it is not in the release image.

The chain on the Pi, run by the `cproc` driver:

    tcc -E -undef (preprocessor) → cproc-qbe (C11 → QBE IL) → qbe (→ arm64 assembly) → as → ld

- GNU `as`, `ld`, `ar`, `nm`, `objdump` and `strip` come from Redox'
  binutils fork (recipe `dev/binutils-gdb`, these tools only); `ranlib` is
  a script running `ar s`. cproc's own preprocessor is not finished, so
  tcc preprocesses.
- Size on top of tcc: 4.2 MB for the compiler chain (`as`, `ld`, `qbe`,
  `cproc`), 5.5 MB more for the archive and object tools.
- Checks: `ion /usr/share/tcc-tests/cproc.ion` (ends with
  `CPROC-TEST done`); language probes, each compiled with cproc and with
  tcc: `ion /usr/share/cproc-probes/run.ion`.

| | cproc + QBE | tcc |
|---|---|---|
| Hello World compile | 0.4 s | 0.1 s |
| Static programs | yes (GNU ld links relibc's TLS descriptors; 17 s) | no |
| Code speed against gcc -O2 | 1.06× to 2.3× slower, total 1.1× | 1.3× to 3.3× slower, total 1.4× |
| Inline asm, statement expressions, computed goto | no | yes |
| `long double`, `_Complex` | no | double precision only / no |
| VLA, `alloca`, `_Thread_local`, C11 | yes | yes |

cproc's code is clearly faster than tcc's (calls 1.4×, floating point
2.2×); it compiles about 3 times slower.

Patches:
- qbe `0001`: never x18 as a scratch register for a store (#127);
  `0002`: float constants read without `fscanf`; `0003`: extern
  thread-local variables on ELF.
- cproc `0001`: Redox target in `configure` (relibc's crt files,
  `/lib/ld.so.1`, gcc's integer type macros); `0002`: a lone `;` in a
  struct is accepted (relibc's `signal.h` has one); `0003`: `volatile`
  loads and stores, kept by a call to an empty function, since QBE has no
  volatile access.

relibc bugs found on the way, worked around, to fix there:
- `fscanf` on a pipe loses its look-ahead character
  ([#338](https://github.com/redox-rpi/redox-rpi/issues/338));
- an empty member declaration in `struct ucontext` in `signal.h` on
  aarch64;
- `as` and `ld` print `TODO: getrusage … not implemented` once per run.

## Open points

- Static linking with tcc (TLSDESC, above).
- The flaky `tcc` check ([#611](https://github.com/redox-rpi/redox-rpi/issues/611)).
- cproc + QBE as a package for the release package repository, and its
  missing language features ([#327](https://github.com/redox-rpi/redox-rpi/issues/327)).
- tcc in upstream Redox' package repository (upstream's
  `wip/dev/lang/tcc` recipe is a stub).
