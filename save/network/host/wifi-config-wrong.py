#!/usr/bin/env python3
"""wifi-config.py with a wrong passphrase, for a test that has to fail.

Usage: wifi-config-wrong.py <path of wifi-config.py> [its arguments]

The network name comes from the settings file as usual. The passphrase is
replaced in memory, so no second file with settings exists at any time.
"""
import importlib.util
import os
import sys

path = os.path.abspath(sys.argv.pop(1))
spec = importlib.util.spec_from_file_location("wifi_config", path)
wifi_config = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wifi_config)
read_settings = wifi_config.read_settings


def wrong(text):
    values = read_settings(text)
    values["psk"] = b"not-the-passphrase"
    return values


wifi_config.read_settings = wrong
sys.exit(wifi_config.main())
