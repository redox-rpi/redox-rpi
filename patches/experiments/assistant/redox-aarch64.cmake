set(CMAKE_SYSTEM_NAME Generic)
set(CMAKE_SYSTEM_PROCESSOR aarch64)
# The cross toolchain of this checkout (scripts/build-image.sh builds it);
# -DREDOX_TC=<dir> uses another one. sysroot/bin, not gcc-install/bin: only
# the sysroot has our relibc (headers, libc, crt*.o); gcc-install keeps the
# copy from Redox's prebuilt archive (#1479).
if(NOT DEFINED REDOX_TC)
  set(REDOX_TC ${CMAKE_CURRENT_LIST_DIR}/../../../upstream/redox/prefix/aarch64-unknown-redox/sysroot/bin)
endif()
set(TC ${REDOX_TC})
set(CMAKE_C_COMPILER ${TC}/aarch64-unknown-redox-gcc)
set(CMAKE_CXX_COMPILER ${TC}/aarch64-unknown-redox-g++)
set(CMAKE_AR ${TC}/aarch64-unknown-redox-ar)
set(CMAKE_RANLIB ${TC}/aarch64-unknown-redox-ranlib)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_EXE_LINKER_FLAGS_INIT "-static")
