#!/usr/bin/env python3
"""A panel that only takes note, for tools/flatpak-test.sh.

It is the desktop's side of the tray protocol (org.kde.StatusNotifierWatcher) on the sandbox's own
session bus. A program that shows an icon in the panel tells the watcher under which name its
icon answers; this one writes that down in $SANDBOX/tray.log and then asks the icon for its id,
as a panel would before drawing it:

    registered <what the program named> by <its connection> – id <what the icon answered>

Needs python-dbus and PyGObject.
"""
import os

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

SANDBOX = os.environ["SANDBOX"]
NAME = "org.kde.StatusNotifierWatcher"
PATH = "/StatusNotifierWatcher"
ITEM = "org.kde.StatusNotifierItem"


def note(line):
    with open(os.path.join(SANDBOX, "tray.log"), "a") as log:
        log.write(line + "\n")


class Watcher(dbus.service.Object):
    def __init__(self, bus):
        self.bus = bus
        self.items = []
        super().__init__(bus, PATH)

    @dbus.service.method(NAME, in_signature="s", out_signature="", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, service, sender=None):
        # What is named is a bus name, or only the icon's path on the caller's own connection
        name, path = (sender, service) if service.startswith("/") else (service, "/StatusNotifierItem")
        self.items.append(name + path)
        try:
            icon = dbus.Interface(self.bus.get_object(name, path), "org.freedesktop.DBus.Properties")
            answer = "id " + str(icon.Get(ITEM, "Id", timeout=5))
        except dbus.DBusException as error:
            answer = "no answer (" + error.get_dbus_name() + ")"
        note("registered %s by %s – %s" % (service, sender, answer))
        self.StatusNotifierItemRegistered(name + path)

    @dbus.service.method(NAME, in_signature="s", out_signature="")
    def RegisterStatusNotifierHost(self, service):
        pass

    @dbus.service.signal(NAME, signature="s")
    def StatusNotifierItemRegistered(self, service):
        pass

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        return self.GetAll(interface)[name]

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, interface):
        return {
            "RegisteredStatusNotifierItems": dbus.Array(self.items, signature="s"),
            "IsStatusNotifierHostRegistered": dbus.Boolean(True),
            "ProtocolVersion": dbus.Int32(0),
        }


def main():
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    name = dbus.service.BusName(NAME, bus, do_not_queue=True)  # noqa: F841 (held for as long as this runs)
    Watcher(bus)
    note("watching")
    GLib.MainLoop().run()


if __name__ == "__main__":
    main()
