-keepattributes *Annotation*, InnerClasses
-keepclassmembers class dev.wrenaudio.app.protocol.** {
    *** Companion;
}
-keepclassmembers class dev.wrenaudio.app.protocol.**$Companion {
    kotlinx.serialization.KSerializer serializer(...);
}
-keep class kotlinx.serialization.** { *; }
-keep class org.bouncycastle.crypto.params.Ed25519** { *; }
-keep class org.bouncycastle.crypto.params.X25519** { *; }
-keep class org.bouncycastle.crypto.signers.Ed25519** { *; }
-keep class org.bouncycastle.math.ec.rfc7748.** { *; }
-keep class org.bouncycastle.math.ec.rfc8032.** { *; }
-keep class dev.wrenaudio.app.audio.NativeAudioEngine { native <methods>; }
