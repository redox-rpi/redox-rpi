import asyncio
import inspect

from . import EventEmitter


class AsyncIOEventEmitter(EventEmitter):
    _tasks = set()

    def _run(self, f, args, kwargs):
        result = f(*args, **kwargs)
        if inspect.isawaitable(result):
            task = asyncio.ensure_future(result)
            self._tasks.add(task)
            task.add_done_callback(self._tasks.discard)
