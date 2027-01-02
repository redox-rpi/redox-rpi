# WebAssembly apps (wasm32-wasip1)

Rust apps built on a PC with `cargo build --target wasm32-wasip1` run on the Pi under a WebAssembly runtime: no rustc on the Pi, one binary for every board. Analysis and numbers: [#1377](https://github.com/redox-rpi/redox-rpi/issues/1377).

## State

- **wasmtime 51** builds from the upstream recipe (`wip/wasm/wasmtime`) and runs on the Pi 3B+ (pi-tests Test 1193). It passes 63 of the 72 wasm32-wasip1 tests of the WASI testsuite. On the Pi a hello world takes 2.4 s from start to exit (native 0.13 s), the CPU benchmark runs at 1.04–1.28× native, and it uses about 60 MB of memory.
- **wasm3** builds with a small patch. It starts fast (0.2 s) and is small, but it is 2–8× slower than native on the Pi, and its simple WASI has no `--dir`, no host environment and no `fd_readdir`.
- **wasmi** does not build: system-interface 0.27 needs rustix 0.38 on Redox.
- Not in any image. Packages only.

Use:

```
wasmtime run --dir /home/user/data --env KEY=value app.wasm arg1 arg2
```

## In progress

- Nothing at the moment.

## Next

Redox gaps that the testsuite found:
- [#1379](https://github.com/redox-rpi/redox-rpi/issues/1379): `fcntl(F_GETFL)` on a directory gives `EBADF`;
- [#1380](https://github.com/redox-rpi/redox-rpi/issues/1380): setting file times from Rust (std, the libc `UTIME_*` values);
- [#1381](https://github.com/redox-rpi/redox-rpi/issues/1381): a user-space `brk` is logged as FATAL (the `wasmtime compile` abort was seen only in QEMU).

After that, wasmtime goes as a package into [redox-rpi/apps](https://github.com/redox-rpi/apps).

## Later

- wasmi, once system-interface moves to rustix 1.x.
- wasm32-wasip2 (components) with wasmtime.
