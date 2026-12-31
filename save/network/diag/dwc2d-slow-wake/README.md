# dwc2d: log slow wakeups (#1272, local diagnostic)

Every wakeup of dwc2d's event loop that takes 1 s or more prints
`dwc2d: slow wake: source N took M ms (rescan parts ...)`. Sources: 0 irq,
1 scheme, 2 time, 3 hotplug, 4 disk.
