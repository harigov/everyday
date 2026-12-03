# Applied to the app's release build, which is minified.
#
# Tauri's own rules keep the plugin class, its @Command, @ActivityCallback
# and @PermissionCallback methods and its constructor, which are found by
# reflection and over JNI. The service, receiver and activities are named
# in the manifest, and AAPT keeps what the manifest names. Said again here
# so that the plugin does not rest on rules it cannot see.
-keep class app.jatayu.phone.PhonePlugin {
  public <init>(android.app.Activity);
  @app.tauri.annotation.Command public <methods>;
  @app.tauri.annotation.ActivityCallback <methods>;
  @app.tauri.annotation.PermissionCallback <methods>;
}

# Debug builds only: the health seed is reached by name (Class.forName), so
# that a release build carries neither it nor the permission to write.
# There is no such class in a release build, and keeping one that is not
# there costs nothing.
-keep class app.jatayu.phone.DebugSeed {
  public static *;
}
