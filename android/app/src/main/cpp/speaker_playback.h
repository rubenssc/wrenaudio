#pragma once

#include "spsc_ring_buffer.h"
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>

class SpeakerPlaybackPipeline {
public:
    static constexpr int Rate = 48000;
    static constexpr uint32_t PlaybackCapacity = 8192;
    static constexpr int MaxResampledFrames = 480 + 8;
    static constexpr int RampFrames = 48; // ~1ms at 48kHz

    static_assert(std::atomic<uint32_t>::is_always_lock_free);

    struct StarvationStats {
        uint32_t events = 0;
        uint32_t callbacks = 0;
        uint32_t zeroFrames = 0;
    };

    void reset() noexcept {
        playback_.clear();
        std::fill_n(lastSpeakerPcm_, 960, 0);
        plcFade_ = 1.f;
        wasRawPlc_ = false;
        lastRawPlcL_ = 0;
        lastRawPlcR_ = 0;
        std::fill_n(speakerHistory_, 8, 0);
        hasSpeakerHistory_ = false;
        speakerPhase_ = 0.;
        driftRatio_ = 1.;
        driftErrorMs_ = 0.;
        driftIntegral_ = 0.;
        hasPlayedOutput_ = false;
        inStarvation_ = false;
        resumeRampPos_ = RampFrames;
        lastOutL_ = 0;
        lastOutR_ = 0;
        starvationEvents_.store(0, std::memory_order_relaxed);
        starvationCallbacks_.store(0, std::memory_order_relaxed);
        starvationZeroFrames_.store(0, std::memory_order_relaxed);
    }

    int queuedFrames() const noexcept {
        const auto samples = playback_.size();
        return samples <= PlaybackCapacity ? static_cast<int>(samples) / 2 : 0;
    }

    bool hasRoomForFrame() const noexcept {
        return playback_.size() <= PlaybackCapacity - 2 * MaxResampledFrames;
    }

    StarvationStats starvationStats() const noexcept {
        return {
            starvationEvents_.load(std::memory_order_relaxed),
            starvationCallbacks_.load(std::memory_order_relaxed),
            starvationZeroFrames_.load(std::memory_order_relaxed),
        };
    }

    double driftRatio() const noexcept { return driftRatio_; }

    void updateBufferHint(int totalBufferedFrames, int targetFrames, int frameSamples) noexcept {
        if (frameSamples <= 0 || totalBufferedFrames <= 0 || targetFrames <= 0) return;
        const double tickScale = static_cast<double>(frameSamples) / 480.0;
        const double errorMs =
            (static_cast<double>(totalBufferedFrames) - targetFrames) / (Rate / 1000.0);
        // Follow persistent clock skew without audible pitch shift on packet bursts.
        driftErrorMs_ += (0.025 * tickScale) * (errorMs - driftErrorMs_);
        driftIntegral_ =
            std::clamp(driftIntegral_ + driftErrorMs_ * (3.0e-8 * tickScale), -0.0012, 0.0012);
        const double command = std::clamp(driftErrorMs_ * 0.00004 + driftIntegral_, -0.0015, 0.0015);
        driftRatio_ += (0.08 * tickScale) * (1.0 + command - driftRatio_);
    }

    bool decodeRawPcm(const uint8_t* src, int bytes, int n, int16_t* pcm) noexcept {
        if (src && bytes != n * 4) return false;
        if (src) {
            for (int i = 0; i < n * 2; ++i) {
                pcm[i] = static_cast<int16_t>(src[2 * i] | (src[2 * i + 1] << 8));
            }
            if (wasRawPlc_) {
                const int fade = std::min(n, RampFrames);
                for (int i = 0; i < fade; ++i) {
                    const float w = static_cast<float>(i + 1) / static_cast<float>(fade + 1);
                    pcm[i * 2] = static_cast<int16_t>(
                        std::clamp(lastRawPlcL_ * (1.f - w) + pcm[i * 2] * w, -32768.f, 32767.f));
                    pcm[i * 2 + 1] = static_cast<int16_t>(
                        std::clamp(lastRawPlcR_ * (1.f - w) + pcm[i * 2 + 1] * w, -32768.f, 32767.f));
                }
                wasRawPlc_ = false;
            }
            std::copy_n(pcm, n * 2, lastSpeakerPcm_);
            plcFade_ = 1.f;
            return true;
        }
        if (plcFade_ <= 0.f) {
            std::fill_n(pcm, n * 2, 0);
        } else {
            constexpr float Pi = 3.14159265358979323846f;
            const float end = std::max(0.f, plcFade_ - (1.f / 3.f + 1.e-6f));
            const float startGain = 0.5f - 0.5f * std::cos(Pi * plcFade_);
            for (int i = 0; i < n; ++i) {
                const float t = static_cast<float>(i) / (n - 1);
                const float gain = 0.5f - 0.5f * std::cos(Pi * (plcFade_ + t * (end - plcFade_)));
                const float taper = 0.5f + 0.5f * std::cos(Pi * t);
                for (int ch = 0; ch < 2; ++ch) {
                    const float correction = (int(lastSpeakerPcm_[(n - 1) * 2 + ch]) -
                                              lastSpeakerPcm_[ch]) *
                                             startGain * taper;
                    pcm[i * 2 + ch] = static_cast<int16_t>(
                        std::clamp(lastSpeakerPcm_[i * 2 + ch] * gain + correction, -32768.f, 32767.f));
                }
            }
            plcFade_ = end;
        }
        wasRawPlc_ = true;
        lastRawPlcL_ = pcm[(n - 1) * 2];
        lastRawPlcR_ = pcm[(n - 1) * 2 + 1];
        return true;
    }

    bool queueFrame(const int16_t* pcm, int frames) noexcept {
        if (!hasSpeakerHistory_) {
            for (int i = 0; i < 4; ++i) std::copy_n(pcm, 2, speakerHistory_ + i * 2);
            hasSpeakerHistory_ = true;
        }
        int16_t out[MaxResampledFrames * 2];
        int count = 0;
        const bool nominal = std::abs(driftRatio_ - 1.0) < 1.e-6;
        if (nominal && speakerPhase_ < 1.e-6) {
            std::copy_n(speakerHistory_ + 4, 4, out);
            std::copy_n(pcm, (frames - 2) * 2, out + 4);
            count = frames;
            speakerPhase_ = 0.0;
        } else {
            const auto sample = [&](int index, int ch) -> double {
                return index < 0 ? speakerHistory_[(index + 4) * 2 + ch] : pcm[index * 2 + ch];
            };
            const int limit = nominal ? frames - static_cast<int>(speakerPhase_) : MaxResampledFrames;
            const double step = nominal ? (frames - speakerPhase_) / limit : driftRatio_;
            while (count < limit && (nominal || speakerPhase_ < frames)) {
                const int i = static_cast<int>(speakerPhase_);
                const double t = speakerPhase_ - i;
                for (int ch = 0; ch < 2; ++ch) {
                    const double a = sample(i - 3, ch), b = sample(i - 2, ch);
                    const double c = sample(i - 1, ch), d = sample(i, ch);
                    const double x =
                        b + 0.5 * t *
                                (c - a +
                                 t * (2 * a - 5 * b + 4 * c - d + t * (3 * (b - c) + d - a)));
                    out[count * 2 + ch] = static_cast<int16_t>(std::clamp(x, -32768.0, 32767.0));
                }
                ++count;
                speakerPhase_ += step;
            }
            speakerPhase_ = nominal ? 0.0 : std::max(0.0, speakerPhase_ - frames);
        }
        std::copy_n(pcm + (frames - 4) * 2, 8, speakerHistory_);
        return playback_.push(out, static_cast<uint32_t>(count * 2));
    }

    // Real-time audio callback: zero allocations, locks, or logging.
    int renderOutput(int16_t* pcm, int32_t frames, float gain) noexcept {
        if (frames <= 0) return 0;
        const uint32_t count = static_cast<uint32_t>(frames) * 2;
        const uint32_t copied = playback_.pop(pcm, count);
        const int32_t copiedFrames = static_cast<int32_t>(copied / 2);

        if (!hasPlayedOutput_) {
            if (copiedFrames == 0) {
                std::fill_n(pcm, count, 0);
                lastOutL_ = 0;
                lastOutR_ = 0;
                return 0;
            }
            hasPlayedOutput_ = true;
            resumeRampPos_ = RampFrames;
        }

        const bool starved = copiedFrames < frames;
        if (copiedFrames > 0 && inStarvation_) {
            inStarvation_ = false;
            resumeRampPos_ = 0;
        }
        if (starved) {
            starvationZeroFrames_.fetch_add(static_cast<uint32_t>(frames - copiedFrames),
                                            std::memory_order_relaxed);
            starvationCallbacks_.fetch_add(1, std::memory_order_relaxed);
            if (!inStarvation_) {
                starvationEvents_.fetch_add(1, std::memory_order_relaxed);
                inStarvation_ = true;
            }
        }

        if (gain == 0.f) {
            std::fill_n(pcm, count, 0);
            lastOutL_ = 0;
            lastOutR_ = 0;
            return 0;
        }

        if (gain != 1.f) {
            for (uint32_t i = 0; i < copied; ++i) {
                pcm[i] = static_cast<int16_t>(pcm[i] * gain);
            }
        }

        if (copiedFrames > 0 && resumeRampPos_ < RampFrames) {
            const int rampCount = std::min<int>(copiedFrames, RampFrames - resumeRampPos_);
            for (int i = 0; i < rampCount; ++i) {
                const float w =
                    static_cast<float>(resumeRampPos_ + i + 1) / static_cast<float>(RampFrames);
                pcm[i * 2] = static_cast<int16_t>(pcm[i * 2] * w);
                pcm[i * 2 + 1] = static_cast<int16_t>(pcm[i * 2 + 1] * w);
            }
            resumeRampPos_ += rampCount;
        }

        if (starved) {
            const int fade = std::min<int>(frames, RampFrames);
            if (copiedFrames >= fade) {
                const int start = copiedFrames - fade;
                for (int i = 0; i < fade; ++i) {
                    const float w = static_cast<float>(fade - 1 - i) / static_cast<float>(fade);
                    pcm[(start + i) * 2] = static_cast<int16_t>(pcm[(start + i) * 2] * w);
                    pcm[(start + i) * 2 + 1] = static_cast<int16_t>(pcm[(start + i) * 2 + 1] * w);
                }
                std::fill(pcm + copied, pcm + count, 0);
            } else {
                const int16_t tailL = copiedFrames > 0 ? pcm[(copiedFrames - 1) * 2] : lastOutL_;
                const int16_t tailR = copiedFrames > 0 ? pcm[(copiedFrames - 1) * 2 + 1] : lastOutR_;
                for (int i = 0; i < copiedFrames; ++i) {
                    const float w = static_cast<float>(fade - 1 - i) / static_cast<float>(fade);
                    pcm[i * 2] = static_cast<int16_t>(pcm[i * 2] * w);
                    pcm[i * 2 + 1] = static_cast<int16_t>(pcm[i * 2 + 1] * w);
                }
                if (tailL != 0 || tailR != 0) {
                    for (int i = copiedFrames; i < fade; ++i) {
                        const float w = static_cast<float>(fade - 1 - i) / static_cast<float>(fade);
                        pcm[i * 2] = static_cast<int16_t>(tailL * w);
                        pcm[i * 2 + 1] = static_cast<int16_t>(tailR * w);
                    }
                    std::fill(pcm + fade * 2, pcm + count, 0);
                } else {
                    std::fill(pcm + copied, pcm + count, 0);
                }
            }
        }

        lastOutL_ = pcm[(frames - 1) * 2];
        lastOutR_ = pcm[(frames - 1) * 2 + 1];

        int peak = 0;
        for (uint32_t i = 0; i < count; ++i) {
            peak = std::max(peak, std::abs(int(pcm[i])));
        }
        return peak;
    }

private:
    SpscRingBuffer<PlaybackCapacity> playback_;
    int16_t lastSpeakerPcm_[960]{};
    float plcFade_ = 1.f;
    bool wasRawPlc_ = false;
    int16_t lastRawPlcL_ = 0;
    int16_t lastRawPlcR_ = 0;
    int16_t speakerHistory_[8]{};
    bool hasSpeakerHistory_ = false;
    double speakerPhase_ = 0.;
    double driftRatio_ = 1.;
    double driftErrorMs_ = 0.;
    double driftIntegral_ = 0.;
    // Callback-thread-only state (reset only when streams are stopped).
    bool hasPlayedOutput_ = false;
    bool inStarvation_ = false;
    int resumeRampPos_ = RampFrames;
    int16_t lastOutL_ = 0;
    int16_t lastOutR_ = 0;
    // Lock-free aggregate counters read off-callback.
    std::atomic<uint32_t> starvationEvents_{0};
    std::atomic<uint32_t> starvationCallbacks_{0};
    std::atomic<uint32_t> starvationZeroFrames_{0};
};
