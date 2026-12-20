# U-Boot script: boot.scr on the card of a Pi in daily use
# (scripts/netboot.sh --retry). Fetches netboot.scr from the server and runs
# it. When anything on the way fails, it says what to look at, on the screen
# too, and tries again every 10 seconds, so the Pi starts by itself once the
# cable or the server is back. Ctrl-C ends it at the U-Boot prompt.
#
# scripts/netboot.sh sets redox_server, redox_dir and redox_http before it.

usb start
setenv autoload no
setenv redox_menu_delay 0
while true; do
    # netboot.scr asks DHCP itself when there is no address.
    setenv ipaddr
    setenv redox_step network
    if dhcp; then
        setenv redox_step server
        setenv serverip ${redox_server}
        setenv redox_script no
        if test "${redox_http}" != none; then
            if wget ${scriptaddr} ${redox_http}${redox_dir}netboot.scr; then setenv redox_script yes; fi
        fi
        if test "${redox_script}" = no; then
            if tftpboot ${scriptaddr} ${redox_dir}netboot.scr; then setenv redox_script yes; fi
        fi
        if test "${redox_script}" = yes; then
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
        echo "  Redox cannot start: no network."
        echo "  Please check the network cable, at the Raspberry Pi and at the other end."
    else
        echo "  Redox cannot start: the server does not answer."
        echo "  Please check that the server is switched on."
    fi
    echo
    echo "  Trying again every 10 seconds. You can leave the Raspberry Pi switched on."
    echo
    sleep 10
done
