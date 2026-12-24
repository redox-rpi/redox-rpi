# Experiment usb-trace

Diagnostic for #1403 (Pi 400 USB stick writes that never complete, Tests
1251 and 1253): xhcid logs every endpoint transfer that waits more than
3 s, with the endpoint context, and every early transfer event it keeps,
drops or matches late. Built after the experiment pi400. Test-only.
