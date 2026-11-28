# Experiment static-userland

Measurement for [#799](https://github.com/redox-rpi/redox-rpi/issues/799)
lever A. `userutils` (`login`, `sudo`, `su`, `passwd`, `id`, ...) and `ion`
are built from source and linked statically: the recipes run
`cookbook_cargo` without `DYNAMIC_INIT`, so Rust keeps its default
`crt-static` for the Redox target. A dynamic program gets its own copy of
`libc.so` from `ld.so` (relibc 0002); a static one carries only the parts
it uses.

Compare `ps` PRIVATE of `login`, `sudo` and `ion` against an image without
the experiment (kernel 0066, #795, for resident numbers).
