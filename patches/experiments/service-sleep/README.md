# Experiment: service-sleep, a service that sleeps while it answers

Adds [`tools/sleeptest`](../../../tools/sleeptest) to the image (#1218). It
serves a scheme and sleeps 1 ms in each read, as a driver does while it waits
for its hardware, and times 200 reads. It is a test experiment
(`config/test-experiments.conf`, `test-only`): every test image has it for
the `service-sleep` check of `scripts/regression-set.py`; releases never do.

```bash
scripts/build-image.sh --experiment service-sleep
```

On the target:

```text
sleeptest          # 200 reads
sleeptest 5000     # more of them
```

Expected: `sleeptest: 200 reads, mean ... ms, worst ... ms`, exit code 0.
Without kernel patch `0098` a read gets no answer in 5 s: exit code 1.
