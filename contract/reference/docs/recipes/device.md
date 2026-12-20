# Recipe: read device and network details

On the **web** and in a linked **iOS** app without collections, add `@exact/device` to `packages` in `app.json`. Neither
operation needs a grant. Import the operation and its result type from
Contract, then send the request from an action.

- `getInfo()` returns `DeviceInfo` with `os` set to `"web"` or `"ios"`, an architecture
  name and a logical CPU count.
- On the web, `getNetwork()` returns `NetworkState`. Allow for `"unknown"` as the
  connection type and a missing `isInternetReachable` value.

See the [Contract example](../../../../modules/PACKAGES.md#call-an-operation).
The package has no `getBattery`, `connection` or `powerState` operation.

**Android, macOS and Linux** refuse both package calls. For the platform
alone, all five targets support the built-in
[`exactPage()`](../../../../modules/BUILTINS.md#read-the-time-the-screen-and-the-page).
