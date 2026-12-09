-keepattributes *Annotation*, InnerClasses
-keepclassmembers class dev.wrenaudio.app.protocol.** {
    *** Companion;
}
-keepclassmembers class dev.wrenaudio.app.protocol.**$Companion {
    kotlinx.serialization.KSerializer serializer(...);
}
-keep class dev.wrenaudio.app.audio.NativeAudioEngine { native <methods>; }
-keep class dev.wrenaudio.app.ui.MainViewModel { public <init>(android.app.Application); }
-keep enum dev.wrenaudio.app.protocol.CodecPreset {
    public static **[] values();
    public static ** valueOf(java.lang.String);
    public static final <fields>;
}
-keep enum dev.wrenaudio.app.protocol.HandshakeFrameKind {
    public static **[] values();
    public static ** valueOf(java.lang.String);
    public static final <fields>;
}
