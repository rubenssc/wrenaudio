#include "audio_engine.h"
#include <jni.h>
#include <new>

namespace {
AudioEngine* engine(jlong handle) { return reinterpret_cast<AudioEngine*>(handle); }
}
#define JNI_AUDIO(name) Java_dev_wrenaudio_app_audio_NativeAudioEngine_##name

extern "C" {

JNIEXPORT jlong JNICALL JNI_AUDIO(nativeCreate)(JNIEnv*, jobject) {
    return reinterpret_cast<jlong>(new (std::nothrow) AudioEngine());
}
JNIEXPORT void JNICALL JNI_AUDIO(nativeDestroy)(JNIEnv*, jobject, jlong h) {
    delete engine(h);
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeStartMic)(JNIEnv*, jobject, jlong h, jint samples,
                                                    jboolean raw, jboolean ns, jfloat gain) {
    return engine(h)->startMic(samples, raw, ns, gain);
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeStopMic)(JNIEnv*, jobject, jlong h) {
    return engine(h)->stopMic();
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeStartSpeaker)(JNIEnv*, jobject, jlong h, jint samples,
                                                        jboolean raw) {
    return engine(h)->startSpeaker(samples, raw);
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeStopSpeaker)(JNIEnv*, jobject, jlong h) {
    return engine(h)->stopSpeaker();
}
JNIEXPORT void JNICALL JNI_AUDIO(nativeSetRecoveryPaused)(JNIEnv*, jobject, jlong h,
                                                          jboolean paused) {
    engine(h)->setRecoveryPaused(paused);
}
JNIEXPORT void JNICALL JNI_AUDIO(nativeSetMicGain)(JNIEnv*, jobject, jlong h, jfloat gain) {
    engine(h)->setMicGain(gain);
}
JNIEXPORT void JNICALL JNI_AUDIO(nativeSetSpeakerGain)(JNIEnv*, jobject, jlong h, jfloat gain) {
    engine(h)->setSpeakerGain(gain);
}
JNIEXPORT jint JNICALL JNI_AUDIO(nativeQueuedSpeakerFrames)(JNIEnv*, jobject, jlong h) {
    return engine(h)->queuedSpeakerFrames();
}
JNIEXPORT jint JNICALL JNI_AUDIO(nativeWaitReadEncodedMicFrame)(JNIEnv* env, jobject, jlong h, jobject buffer,
                                                               jint capacity, jint timeoutMs) {
    auto* dst = static_cast<uint8_t*>(env->GetDirectBufferAddress(buffer));
    return dst && capacity > 0 && capacity <= env->GetDirectBufferCapacity(buffer)
        ? engine(h)->waitReadMic(dst, capacity, timeoutMs) : 0;
}
JNIEXPORT void JNICALL JNI_AUDIO(nativeWakeMic)(JNIEnv*, jobject, jlong h) {
    engine(h)->wakeMicWaiters();
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeIsLastMicFrameSilent)(JNIEnv*, jobject, jlong h) {
    return engine(h)->isLastMicFrameSilent();
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeWriteEncodedSpeakerFrame)(JNIEnv* env, jobject,
                                                                    jlong h, jobject buffer, jint bytes) {
    auto* src = static_cast<const uint8_t*>(env->GetDirectBufferAddress(buffer));
    return src && bytes > 0 && bytes <= env->GetDirectBufferCapacity(buffer)
        && engine(h)->writeSpeaker(src, bytes);
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeDecodeSpeakerPlc)(JNIEnv*, jobject, jlong h) {
    return engine(h)->speakerPlc();
}
JNIEXPORT jboolean JNICALL JNI_AUDIO(nativeWriteEncodedSpeakerFec)(JNIEnv* env, jobject, jlong h,
                                                                  jobject buffer, jint bytes) {
    auto* src = static_cast<const uint8_t*>(env->GetDirectBufferAddress(buffer));
    return src && bytes > 0 && bytes <= env->GetDirectBufferCapacity(buffer)
        && engine(h)->writeSpeakerFec(src, bytes);
}
JNIEXPORT void JNICALL JNI_AUDIO(nativeUpdateSpeakerDriftHint)(JNIEnv*, jobject, jlong h,
                                                               jint totalBufferedFrames, jint targetFrames) {
    engine(h)->updateSpeakerBufferHint(totalBufferedFrames, targetFrames);
}
JNIEXPORT void JNICALL JNI_AUDIO(nativeGetSpeakerPlaybackStats)(JNIEnv* env, jobject, jlong h, jlongArray out) {
    if (!out || env->GetArrayLength(out) < 4) return;
    uint32_t events = 0, callbacks = 0, zeroFrames = 0;
    int32_t xruns = -1;
    engine(h)->speakerPlaybackStats(events, callbacks, zeroFrames, xruns);
    const jlong values[4] = {
        static_cast<jlong>(events),
        static_cast<jlong>(callbacks),
        static_cast<jlong>(zeroFrames),
        static_cast<jlong>(xruns),
    };
    env->SetLongArrayRegion(out, 0, 4, values);
}
JNIEXPORT jlong JNICALL JNI_AUDIO(nativeGetLevels)(JNIEnv*, jobject, jlong h) {
    const auto mic = static_cast<uint32_t>(engine(h)->micPeak() * 32768.f);
    const auto spk = static_cast<uint32_t>(engine(h)->speakerPeak() * 32768.f);
    return (static_cast<jlong>(mic) << 32) | spk;
}

}
