"""Lab values for Python scripts, as scripts/lab-env.sh reads them: the
environment first, then lab.env, then the default there. "" if it has none."""
import os
import subprocess


def lab_value(key):
    script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "lab-env.sh")
    return subprocess.run(["bash", "-c", '. "$1"; printf %s "${!2:-}"', "lab_env", script, key],
                          capture_output=True, text=True, check=True).stdout
