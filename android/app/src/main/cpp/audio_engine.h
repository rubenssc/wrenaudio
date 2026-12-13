#pragma once

#include "spsc_ring_buffer.h"
#include <oboe/LatencyTuner.h>
#include <oboe/Oboe.h>
#include <opus.h>
#include <memory>
#include <mutex>
#include <condition_variable>
#include <thread>

enum class AudioProfile { Idle, SpeakerOnly, MicOnly, FullDuplexAec };

class AudioEngine final : public oboe::AudioStreamDataCallback {
public:
    AudioEngine();
    ~AudioEngine() override;
    bool startMic(int samples, bool raw, bool suppression, float gainDb);
    bool stopMic();
    bool startSpeaker(int samples, bool raw);
    bool stopSpeaker();
    void setRecoveryPaused(bool paused);
    void setMicGain(float db);
    void setSpeakerGain(float gain);
    int queuedSpeakerFrames() const;
    int waitReadMic(uint8_t* dst, int capacity, int timeoutMs);
    void wakeMicWaiters();
    bool isLastMicFrameSilent() const { return lastMicSilent_.load(std::memory_order_relaxed); }
    bool writeSpeaker(const uint8_t* src, int bytes);
    bool writeSpeakerFec(const uint8_t* nextPacket, int bytes);
    bool speakerPlc();
    void updateSpeakerBufferHint(int totalBufferedFrames, int targetFrames);
    float micPeak() const { return micPeak_.load(std::memory_order_relaxed); }
    float speakerPeak() const { return speakerPeak_.load(std::memory_order_relaxed); }

    oboe::DataCallbackResult onAudioReady(oboe::AudioStream*, void*, int32_t) override;
private:
    struct StreamRecovery final {
        std::condition_variable wake;
        std::atomic<uint64_t> failedGeneration{0};
        void requestReopen(uint64_t generation) {
            uint64_t prev = failedGeneration.load(std::memory_order_relaxed);
            while (prev < generation &&
                   !failedGeneration.compare_exchange_weak(
                       prev, generation, std::memory_order_release, std::memory_order_relaxed)) {}
            wake.notify_one();
        }
    };
    struct StreamErrorForwarder final : oboe::AudioStreamErrorCallback {
        std::weak_ptr<StreamRecovery> recovery;
        uint64_t generation;
        StreamErrorForwarder(std::weak_ptr<StreamRecovery> target, uint64_t gen)
            : recovery(std::move(target)), generation(gen) {}
        void onErrorAfterClose(oboe::AudioStream*, oboe::Result) override {
            if (auto target = recovery.lock()) {
                target->requestReopen(generation);
            }
        }
    };
    struct Format {
        int samples = 0;
        bool raw = false;
    };
    AudioProfile profile() const;
    bool switchStreams();
    bool openStream(bool input, AudioProfile profile, uint64_t generation);
    void closeStreams();
    void recover();
    int readMic(uint8_t* dst, int capacity);
    bool decodeSpeaker(const uint8_t* src, int bytes, bool fec = false);
    bool queueSpeaker(const int16_t* pcm, int frames);

    std::mutex mutex_, micReadMutex_, speakerWriteMutex_;
    bool shutdown_ = false;
    bool recoveryPaused_ = false;
    bool retryPending_ = false;
    uint64_t streamGeneration_ = 0;
    std::shared_ptr<StreamRecovery> recovery_ = std::make_shared<StreamRecovery>();
    std::shared_ptr<oboe::AudioStream> input_, output_;
    std::unique_ptr<oboe::LatencyTuner> latencyTuner_;
    OpusEncoder* encoder_ = nullptr;
    OpusDecoder* decoder_ = nullptr;
    Format mic_, speaker_;
    bool suppression_ = false;
    std::atomic<float> gain_{1}, speakerGain_{1}, micPeak_{0}, speakerPeak_{0};
    std::atomic<int> micSamplesAtomic_{0};
    std::atomic<uint32_t> micSeq_{0}, micWaiters_{0};
    std::atomic<bool> lastMicSilent_{false};
    int16_t lastSpeakerPcm_[960]{};
    float plcFade_ = 1.f;
    int16_t speakerHistory_[8]{};
    double speakerPhase_ = 0., driftRatio_ = 1., driftErrorMs_ = 0., driftIntegral_ = 0.;
    bool hasSpeakerHistory_ = false;
    SpscRingBuffer<4096> capture_;
    SpscRingBuffer<8192> playback_;
    std::thread worker_;
};
