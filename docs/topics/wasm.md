# WebAssembly apps (wasm32-wasip1)

Rust apps built on a PC with `cargo build --target wasm32-wasip1` run on the Pi under a WebAssembly runtime: no rustc on the Pi, one binary for every board. Analysis and numbers: [#1377](https://github.com/redox-rpi/redox-rpi/issues/1377).

## State

- **wasmtime 51** builds from the upstream recipe (`wip/wasm/wasmtime`) and runs in QEMU raspi3b. It passes 63 of the 72 wasm32-wasip1 tests of the WASI testsuite, and its speed is 1.2–1.5× native. Its start is slow (about 12 s in QEMU), because loading the 43 MB binary is slow.
- **wasm3** builds with a small patch. It starts fast and is small, but it is 17–39× slower than native, and its simple WASI has no `--dir`, no host environment and no `fd_readdir`.
- **wasmi** does not build: system-interface 0.27 needs rustix 0.38 on Redox.
- Not in any image. Packages only.

Use:

```
wasmtime run --dir /home/user/data --env KEY=value app.wasm arg1 arg2
```

## In progress

- Real Pi 3B+: pi-tests Test 1193 (start time, speed, testsuite).

## Next

Redox gaps that the testsuite found (see #1377):
- `fcntl(F_GETFL)` on a directory gives `EBADF`;
- setting file times (`futimens`);
- `wasmtime compile` ends in a BRK abort that the kernel treats as fatal;
- the start time of large binaries.

After that, wasmtime goes as a package into [redox-rpi/apps](https://github.com/redox-rpi/apps).

## Later

- wasmi, once system-interface moves to rustix 1.x.
- wasm32-wasip2 (components) with wasmtime.
