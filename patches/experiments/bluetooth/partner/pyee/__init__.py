"""The part of the package `pyee` that Bumble uses, so the check needs no
installation."""


class EventEmitter:
    def __init__(self):
        self._handlers = {}

    def on(self, event, f=None):
        if f is None:
            return lambda g: self.on(event, g)
        self._handlers.setdefault(event, []).append((f, f))
        return f

    add_listener = on

    def once(self, event, f=None):
        if f is None:
            return lambda g: self.once(event, g)

        def run(*args, **kwargs):
            self.remove_listener(event, f)
            return f(*args, **kwargs)

        self._handlers.setdefault(event, []).append((f, run))
        return f

    def remove_listener(self, event, f):
        handlers = self._handlers.get(event, [])
        for entry in handlers:
            if entry[0] == f:
                handlers.remove(entry)
                return
        raise KeyError(f)

    def remove_all_listeners(self, event=None):
        if event is None:
            self._handlers.clear()
        else:
            self._handlers.pop(event, None)

    def listeners(self, event):
        return [f for f, _ in self._handlers.get(event, [])]

    def _run(self, f, args, kwargs):
        f(*args, **kwargs)

    def emit(self, event, *args, **kwargs):
        handlers = list(self._handlers.get(event, []))
        for _, f in handlers:
            self._run(f, args, kwargs)
        return bool(handlers)
