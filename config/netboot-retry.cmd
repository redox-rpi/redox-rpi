# U-Boot script: boot.scr on the card of a Pi in daily use
# (scripts/netboot.sh --retry). Fetches netboot.scr from the server and runs
# it. When anything on the way fails, it says what to look at, on the screen
# too. A card with the root filesystem on it then starts its own kernel and
# initfs. Any other card has nothing to start: the Pi tries again every
# 10 seconds, so it starts by itself once the cable or the server is back.
# Ctrl-C ends it at the U-Boot prompt.
#
# scripts/netboot.sh sets redox_server, redox_dir and redox_http before it.
#
# A card with the root filesystem on it (make-sdcard.sh --boot-version) has
# the file redox-boot.txt next to this script, with one line:
#   redox_version=<name>
# Then everything comes from <redox_dir><name>/, so the kernel from the server
# is always the one that belongs to the system on this card. An update of the
# card writes the new name last. Such a card also has redox-bootloader.efi. It
# is not in EFI/BOOT, where U-Boot might start it without asking the server.

setenv redox_from_card ${devtype} ${devnum}:${distro_bootpart}
setenv redox_version
if load ${devtype} ${devnum}:${distro_bootpart} ${scriptaddr} redox-boot.txt; then
    env import -t ${scriptaddr} ${filesize} redox_version
fi
if test -n "${redox_version}"; then setenv redox_dir ${redox_dir}${redox_version}/; fi

usb start
setenv autoload no
setenv redox_menu_delay 0
while true; do
    # netboot.scr asks DHCP itself when there is no address.
    setenv ipaddr
    # Two tries each: right after a restart the Pi 400 may need a moment
    # before DHCP or a load works (#394). U-Boot waits 10 s for DHCP and
    # about 6 s for a server that is off; it has no setting for that.
    setenv redox_step network
    for try in 1 2; do
        if test "${redox_step}" = network; then
            if dhcp; then setenv redox_step server; else sleep 2; fi
        fi
    done
    if test "${redox_step}" = server; then
        setenv serverip ${redox_server}
        # Only over TFTP: it is small, and HTTP would double the wait.
        for try in 1 2; do
            if test "${redox_step}" = server; then
                if tftpboot ${scriptaddr} ${redox_dir}netboot.scr; then setenv redox_step image; else sleep 2; fi
            fi
        done
        if test "${redox_step}" = image; then
            # Comes back only when the image or the bootloader did not load.
            setenv redox_menu_done
            source ${scriptaddr}
            # The next try makes the RAM disk again.
            blkmap destroy redox
        fi
    fi
    cls
    echo
    if test "${redox_step}" = network; then
        echo "  No network. Please check the network cable, at the Raspberry Pi and"
        echo "  at the other end."
    elif test "${redox_step}" = server; then
        echo "  The server does not answer. Please check that it is switched on."
        if test -n "${redox_version}"; then
            echo "  (If it is on: it may no longer have version ${redox_version}.)"
        fi
    else
        echo "  The files for Redox on the server did not load."
    fi
    echo
    if load ${redox_from_card} ${kernel_addr_r} redox-bootloader.efi; then
        echo "  Starting Redox from the SD card."
        echo
        sleep 3
        bootefi ${kernel_addr_r} ${fdtcontroladdr}
    fi
    echo "  Redox cannot start."
    echo "  Trying again every 10 seconds. You can leave the Raspberry Pi switched on."
    echo
    sleep 10
done
