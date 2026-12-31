import sys

C = "A signal interrupts the wait (EINTR): wait again (redox-rpi#1728)."


def m(var, name, ind, interrupt="err.is_interrupt()", tail="continue"):
    i = " " * ind
    return (f"{i}// {C}\n"
            f"{i}let event = match {var} {{\n"
            f"{i}    Ok(event) => event,\n"
            f"{i}    Err(err) if {interrupt} => {tail},\n"
            f"{i}    Err(err) => panic!(\"{name}: {{err}}\"),\n"
            f"{i}}};\n")


edits = {
    "drivers/storage/bcm2835-sdhostd/src/main.rs": [(
        "        let event = event.unwrap();\n",
        m("event", "bcm2835-sdhostd: failed to get an event", 8))],
    "drivers/storage/lived/src/main.rs": [(
        "        match event.unwrap().user_data {\n",
        m("event", "lived: failed to get an event", 8) + "        match event.user_data {\n")],
    "drivers/graphics/fbcond/src/main.rs": [(
        "        let event = event.expect(\"fbcond: failed to read event from event queue\");\n",
        m("event", "fbcond: failed to read event from event queue", 8))],
    "drivers/graphics/fbbootlogd/src/main.rs": [(
        "        match event.expect(\"fbbootlogd: failed to get event\").user_data {\n",
        m("event", "fbbootlogd: failed to get event", 8) + "        match event.user_data {\n")],
    "ptyd/src/main.rs": [(
        "        let event = event_res.expect(\"pty: failed to read from event queue\");\n",
        m("event_res", "pty: failed to read from event queue", 8))],
    "ramfs/src/main.rs": [(
        "        let event = event_queue.next_event().unwrap();\n",
        m("event_queue.next_event()", "ramfs: failed to get an event", 8))],
    "bootstrap/src/procmgr.rs": [(
        "        let event = queue.next_event().expect(\"failed to get next event\");\n",
        m("queue.next_event()", "failed to get next event", 8, "err.errno == EINTR"))],
    "getty/src/main.rs": [(
        "        event_queue\n            .poll(&mut events, timeout)\n            .expect(\"getty: failed to read event file\");\n",
        f"        // {C}\n"
        "        match event_queue.poll(&mut events, timeout) {\n"
        "            Ok(()) => {}\n"
        "            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue 'events,\n"
        "            Err(err) => panic!(\"getty: failed to read event file: {err}\"),\n"
        "        }\n")],
}

for path, reps in edits.items():
    s = open(path).read()
    for old, new in reps:
        if s.count(old) != 1:
            sys.exit(f"{path}: found {s.count(old)} times")
        s = s.replace(old, new)
    open(path, "w").write(s)
    print("ok", path)
