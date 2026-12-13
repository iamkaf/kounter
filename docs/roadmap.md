# Still open

What the 11 Dec audit asked for that Kounter doesn't do yet, and why.

## End a whole process tree

Ending a process and everything under it is not offered yet. The app only knows a process's
children from the list it was sent, and that list is filtered (by the filter box, **Mine**,
**Uses GPU**, or the per-app view), so the app can't be sure it has every descendant, and
children can be born while the signals go out. Doing it properly belongs in the collector: a
method that walks `/proc` for the process's descendants at the moment it signals them,
checking each one's start time so a reused PID is never hit. That is a new D-Bus method and a
new confirmation in the app, more than a patch release should carry.

Until then, the tree view shows the children; select each one and end it, or end the parent
and let the children follow if they are tied to it.
