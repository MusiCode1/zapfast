"""A panel's tray, as far as an app can tell, and a place for KWin's scripts
to report to. Writes what it hears in $DESK."""

import os
import pathlib

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

DESK = pathlib.Path(os.environ["DESK"])
WATCHER = "org.kde.StatusNotifierWatcher"
dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()


class Watcher(dbus.service.Object):
    items = []

    @dbus.service.method(WATCHER, in_signature="s", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, service, sender=None):
        name = sender if service.startswith("/") else service
        self.items.append(name)
        (DESK / "item").write_text(name)

    @dbus.service.method(WATCHER, in_signature="s")
    def RegisterStatusNotifierHost(self, service):
        pass

    @dbus.service.method(
        dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v"
    )
    def Get(self, interface, name):
        return self.GetAll(interface)[name]

    @dbus.service.method(
        dbus.PROPERTIES_IFACE, in_signature="s", out_signature="a{sv}"
    )
    def GetAll(self, interface):
        return {
            "RegisteredStatusNotifierItems": dbus.Array(
                self.items, signature="s"
            ),
            "IsStatusNotifierHostRegistered": True,
            "ProtocolVersion": 0,
        }

    @dbus.service.signal(WATCHER)
    def StatusNotifierHostRegistered(self):
        pass


class Report(dbus.service.Object):
    @dbus.service.method("rocks.zapfast.Desk", in_signature="s")
    def Report(self, text):
        (DESK / "report.tmp").write_text(text)
        (DESK / "report.tmp").rename(DESK / "report")


names = [
    dbus.service.BusName(WATCHER, bus),
    dbus.service.BusName("rocks.zapfast.Desk", bus),
]
Watcher(bus, "/StatusNotifierWatcher")
Report(bus, "/")
(DESK / "bus-ready").write_text("")
GLib.MainLoop().run()
