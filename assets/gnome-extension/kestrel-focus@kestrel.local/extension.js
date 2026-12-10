import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const BUS_NAME = 'org.kestrel.Focus';
const OBJECT_PATH = '/org/kestrel/Focus';

const IFACE_XML = `
<node>
  <interface name="org.kestrel.Focus">
    <method name="FocusWindow">
      <arg type="s" direction="in" name="app_id"/>
      <arg type="s" direction="in" name="wm_class"/>
      <arg type="s" direction="in" name="title"/>
      <arg type="b" direction="out" name="focused"/>
    </method>
    <method name="ListWindows">
      <arg type="s" direction="out" name="windows_json"/>
    </method>
    <method name="ActiveWindow">
      <arg type="s" direction="out" name="active_json"/>
    </method>
  </interface>
</node>`;

const lower = value => (value ?? '').toString().toLowerCase();

const windowInfo = window => {
  const tracker = Shell.WindowTracker.get_default();
  const app = tracker.get_window_app(window);
  return {
    id: String(window.get_id()),
    title: window.get_title() ?? '',
    wm_class: window.get_wm_class() ?? '',
    wm_class_instance: window.get_wm_class_instance() ?? '',
    app_id: app ? app.get_id() : '',
    app_name: app ? app.get_name() : '',
    pid: window.get_pid(),
  };
};

const matches = (window, appId, wmClass, title) => {
  const info = windowInfo(window);
  const wantedApp = lower(appId);
  const wantedClass = lower(wmClass);
  const wantedTitle = lower(title);

  if (wantedApp && lower(info.app_id) === wantedApp)
    return true;

  if (wantedClass &&
      (lower(info.wm_class) === wantedClass ||
       lower(info.wm_class_instance) === wantedClass))
    return true;

  // Title is only a fallback for apps whose desktop id / WM class is missing.
  if (!wantedApp && !wantedClass && wantedTitle)
    return lower(info.title).includes(wantedTitle);

  return false;
};

class KestrelFocusService {
  FocusWindow(appId, wmClass, title) {
    const windows = global.display
      .get_tab_list(Meta.TabList.NORMAL_ALL, null)
      .filter(window => !window.is_skip_taskbar());

    const window = windows.find(candidate => matches(candidate, appId, wmClass, title));
    if (!window) return false;

    const workspace = window.get_workspace();
    const activeWorkspace = global.workspace_manager.get_active_workspace();
    if (workspace && workspace !== activeWorkspace)
      workspace.activate(global.get_current_time());

    if (window.minimized)
      window.unminimize();

    Main.activateWindow(window, global.get_current_time());
    return true;
  }

  ListWindows() {
    const windows = global.display
      .get_tab_list(Meta.TabList.NORMAL_ALL, null)
      .filter(window => !window.is_skip_taskbar())
      .map(windowInfo);
    return JSON.stringify(windows);
  }

  ActiveWindow() {
    const window = global.display.focus_window;
    return JSON.stringify(window ? windowInfo(window) : null);
  }
}

export default class KestrelFocusExtension extends Extension {
  enable() {
    this._service = new KestrelFocusService();
    this._exported = Gio.DBusExportedObject.wrapJSObject(IFACE_XML, this._service);
    this._exported.export(Gio.DBus.session, OBJECT_PATH);
    this._nameOwner = Gio.bus_own_name(
      Gio.BusType.SESSION,
      BUS_NAME,
      Gio.BusNameOwnerFlags.NONE,
      null,
      null,
      null,
    );
  }

  disable() {
    if (this._nameOwner) {
      Gio.bus_unown_name(this._nameOwner);
      this._nameOwner = 0;
    }
    if (this._exported) {
      this._exported.unexport();
      this._exported = null;
    }
    this._service = null;
  }
}
