# Experiment: os-test

For [#1393](https://github.com/redox-rpi/redox-rpi/issues/1393) and
[#1395](https://github.com/redox-rpi/redox-rpi/issues/1395).
[os-test](https://gitlab.com/sortix/os-test) is a POSIX conformance suite.
This experiment puts upstream's `os-test-bins` package in a test image: the
tests are compiled on the build host and are in `/home/user/os-test`.

The recipe in `recipes/tests/os-test-bins` is upstream's, with one change.
Upstream passes `EXTRA_LDFLAGS=` on the make command line. A command-line
variable replaces os-test's own `EXTRA_LDFLAGS += -lintl -liconv` for
`OS=Redox` (in `misc/GNUmakefile.shared`), so every `iconv` and `libintl`
test failed to link. The recipe passes `-lintl -liconv` itself and lists
`libiconv` and `gettext` as package dependencies, so the shared libraries
are in the image.

Run a test from its suite directory, as os-test's `misc/run.sh` does:

```sh
cd /home/user/os-test/basic
./iconv/iconv_open; echo $?
./libintl/gettext; echo $?
./math/fma; echo $?
```

A test prints nothing and exits 0 when it passes. The expected output of the
other suites is in `<suite>.expect/`.
