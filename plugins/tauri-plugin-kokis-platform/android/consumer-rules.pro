# Keep Tauri v2 plugin entry point, @Command handlers, and @InvokeArg Jackson models under R8.
-keepattributes Signature,RuntimeVisibleAnnotations

-keep @app.tauri.annotation.TauriPlugin public class com.thxrul.kokis.platform.** {
    @app.tauri.annotation.Command public <methods>;
    @app.tauri.annotation.PermissionCallback public <methods>;
    @app.tauri.annotation.ActivityCallback public <methods>;
    public <init>(...);
}

-keep class com.thxrul.kokis.platform.KokisPlatformPlugin {
    public <init>(android.app.Activity);
    @app.tauri.annotation.Command public <methods>;
}

-keep @app.tauri.annotation.InvokeArg public class com.thxrul.kokis.platform.** {
    *;
}
