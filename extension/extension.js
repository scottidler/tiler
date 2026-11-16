// window-control@scottidler: the shell-side actuator for the `tiler` CLI.
//
// Holds no policy. It reports the work area and the active workspace's windows,
// and moves one window to a rect on request. Rect math, matching, and config all
// live in the Rust binary, because changing this file costs a log-out/in on Wayland.
//
//   name      : org.scottidler.WindowControl
//   object    : /org/scottidler/WindowControl
//   interface : org.scottidler.WindowControl
//     GetWorkArea()                 -> (iiii)  x, y, w, h of the primary monitor's work area
//     GetWindows()                  -> (s)     JSON array, MRU order, active workspace only
//     PlaceWindow(u id, iiii rect)  -> (siiii) status, final frame rect
//
// D-Bus shape copied from wispr-flow-window-bridge@wispr.flow; the move sequence
// from tactile@lundal.io `moveWindow` (GNOME 49+ maximize API only).

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const BUS_NAME = 'org.scottidler.WindowControl';
const OBJECT_PATH = '/org/scottidler/WindowControl';

const TICK_MS = 20;
const MAX_TICKS = 5;
const DEADLINE_US = 250 * 1000;

const IFACE_XML = `
<node>
  <interface name="org.scottidler.WindowControl">
    <method name="GetWorkArea">
      <arg type="i" direction="out" name="x"/>
      <arg type="i" direction="out" name="y"/>
      <arg type="i" direction="out" name="w"/>
      <arg type="i" direction="out" name="h"/>
    </method>
    <method name="GetWindows">
      <arg type="s" direction="out" name="json"/>
    </method>
    <method name="PlaceWindow">
      <arg type="u" direction="in" name="id"/>
      <arg type="i" direction="in" name="x"/>
      <arg type="i" direction="in" name="y"/>
      <arg type="i" direction="in" name="w"/>
      <arg type="i" direction="in" name="h"/>
      <arg type="s" direction="out" name="status"/>
      <arg type="i" direction="out" name="x"/>
      <arg type="i" direction="out" name="y"/>
      <arg type="i" direction="out" name="w"/>
      <arg type="i" direction="out" name="h"/>
    </method>
  </interface>
</node>`;

function rectOf(r) {
    return {x: r.x, y: r.y, w: r.width, h: r.height};
}

function sameRect(a, b) {
    return a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;
}

function within(inner, outer) {
    return inner.x >= outer.x && inner.y >= outer.y &&
        inner.x + inner.w <= outer.x + outer.w &&
        inner.y + inner.h <= outer.y + outer.h;
}

function activeWorkspace() {
    return global.workspace_manager.get_active_workspace();
}

function primaryWorkArea() {
    return rectOf(activeWorkspace().get_work_area_for_monitor(global.display.get_primary_monitor()));
}

// Tactile's isEntireWorkAreaWidth / isEntireWorkAreaHeight: the rect sits inside some
// monitor's work area and spans it on that axis.
function spansWorkArea(target, axis) {
    const ws = activeWorkspace();
    for (let i = 0; i < global.display.get_n_monitors(); i++) {
        const wa = rectOf(ws.get_work_area_for_monitor(i));
        if (!within(target, wa))
            continue;
        if (axis === 'x' && target.x === wa.x && target.w === wa.w)
            return true;
        if (axis === 'y' && target.y === wa.y && target.h === wa.h)
            return true;
    }
    return false;
}

function findWindow(id) {
    for (const actor of global.get_window_actors()) {
        const win = actor.meta_window;
        if (win && win.get_stable_sequence() === id)
            return win;
    }
    return null;
}

// Status for a window that must not be moved, or null when it may be.
function blockedStatus(win) {
    if (win.is_fullscreen())
        return 'fullscreen';
    if (win.minimized)
        return 'minimized';
    return null;
}

function reply(invocation, status, rect) {
    invocation.return_value(new GLib.Variant('(siiii)', [status, rect.x, rect.y, rect.w, rect.h]));
}

export default class WindowControlExtension extends Extension {
    enable() {
        // id -> {invocation, win, target, sourceId, unmanagingId, rect}
        this._pending = new Map();
        this._dbusImpl = Gio.DBusExportedObject.wrapJSObject(IFACE_XML, this);
        this._dbusImpl.export(Gio.DBus.session, OBJECT_PATH);
        this._ownerId = Gio.bus_own_name_on_connection(
            Gio.DBus.session,
            BUS_NAME,
            Gio.BusNameOwnerFlags.REPLACE,
            null,
            null
        );
    }

    disable() {
        // Every pending caller gets an answer before its loop source goes away.
        for (const op of [...this._pending.values()])
            this._finish(op, 'disabled');
        this._pending = null;

        if (this._ownerId) {
            Gio.bus_unown_name(this._ownerId);
            this._ownerId = 0;
        }
        if (this._dbusImpl) {
            this._dbusImpl.unexport();
            this._dbusImpl = null;
        }
    }

    GetWorkArea() {
        const wa = primaryWorkArea();
        return [wa.x, wa.y, wa.w, wa.h];
    }

    GetWindows() {
        const ws = activeWorkspace();
        const out = [];
        // MRU order. Mutter's tab list also carries demands-attention windows from other
        // workspaces, so located_on_workspace() is the real workspace filter.
        for (const win of global.display.get_tab_list(Meta.TabList.NORMAL, ws)) {
            if (!win || win.window_type !== Meta.WindowType.NORMAL || win.is_skip_taskbar())
                continue;
            if (!win.located_on_workspace(ws))
                continue;
            const r = rectOf(win.get_frame_rect());
            out.push({
                'id': win.get_stable_sequence(),
                'wm-class': win.get_wm_class() ?? '',
                'title': win.get_title() ?? '',
                'focused': win.has_focus(),
                'minimized': win.minimized,
                'maximized': win.get_maximize_flags() === Meta.MaximizeFlags.BOTH,
                'fullscreen': win.is_fullscreen(),
                'x': r.x,
                'y': r.y,
                'w': r.w,
                'h': r.h,
            });
        }
        return JSON.stringify(out);
    }

    // GJS dispatches `<Method>Async(params, invocation)` when no sync `<Method>` exists and
    // leaves the reply to us, so the caller waits until the move loop ends.
    PlaceWindowAsync([id, x, y, w, h], invocation) {
        if (w < 1 || h < 1) {
            invocation.return_dbus_error('org.freedesktop.DBus.Error.InvalidArgs',
                `PlaceWindow: width and height must be >= 1, got ${w}x${h}`);
            return;
        }
        const target = {x, y, w, h};

        const previous = this._pending.get(id);
        if (previous)
            this._finish(previous, 'superseded');

        const win = findWindow(id);
        if (!win) {
            reply(invocation, 'gone', {x: 0, y: 0, w: 0, h: 0});
            return;
        }
        const blocked = blockedStatus(win);
        if (blocked) {
            reply(invocation, blocked, rectOf(win.get_frame_rect()));
            return;
        }

        if (win.get_maximize_flags())
            win.set_unmaximize_flags(Meta.MaximizeFlags.BOTH);
        win.move_resize_frame(true, x, y, w, h);
        if (spansWorkArea(target, 'x'))
            win.set_maximize_flags(Meta.MaximizeFlags.HORIZONTAL);
        else
            win.set_unmaximize_flags(Meta.MaximizeFlags.HORIZONTAL);
        if (spansWorkArea(target, 'y'))
            win.set_maximize_flags(Meta.MaximizeFlags.VERTICAL);
        else
            win.set_unmaximize_flags(Meta.MaximizeFlags.VERTICAL);

        const op = {id, invocation, win, target, sourceId: 0, unmanagingId: 0, rect: rectOf(win.get_frame_rect())};
        op.unmanagingId = win.connect('unmanaging', () => this._finish(op, 'gone'));
        const deadline = GLib.get_monotonic_time() + DEADLINE_US;
        let tick = 0;
        op.sourceId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, TICK_MS, () => {
            tick += 1;
            const status = this._tick(op, tick, deadline);
            if (status === null)
                return GLib.SOURCE_CONTINUE;
            // Returning SOURCE_REMOVE drops the source; _finish must not remove it again.
            op.sourceId = 0;
            this._finish(op, status);
            return GLib.SOURCE_REMOVE;
        });
        this._pending.set(id, op);
    }

    // One retry tick. Returns the final status, or null to keep going.
    _tick(op, tick, deadline) {
        const blocked = blockedStatus(op.win);
        if (blocked)
            return blocked;
        op.rect = rectOf(op.win.get_frame_rect());
        if (sameRect(op.rect, op.target))
            return 'ok';
        if (tick >= MAX_TICKS || GLib.get_monotonic_time() >= deadline)
            return 'no-fit';
        // A window whose minimum size exceeds the tile may only resize on move_resize_frame,
        // and Wayland moves are glitchy: alternate the two calls, as Tactile does.
        const {x, y, w, h} = op.target;
        if (tick % 2 === 1)
            op.win.move_frame(true, x, y);
        else
            op.win.move_resize_frame(true, x, y, w, h);
        return null;
    }

    // Reply first, then tear down: the caller is answered before its source is removed.
    _finish(op, status) {
        if (status !== 'gone')
            op.rect = rectOf(op.win.get_frame_rect());
        reply(op.invocation, status, op.rect);
        if (this._pending.get(op.id) === op)
            this._pending.delete(op.id);
        if (op.sourceId) {
            GLib.Source.remove(op.sourceId);
            op.sourceId = 0;
        }
        if (op.unmanagingId) {
            op.win.disconnect(op.unmanagingId);
            op.unmanagingId = 0;
        }
    }
}
