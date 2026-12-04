#pragma once

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>

template <uint32_t Capacity>
class SpscRingBuffer {
    static_assert(Capacity > 0 && Capacity < (1u << 31) && !(Capacity & (Capacity - 1)));
    static_assert(std::atomic<uint32_t>::is_always_lock_free);
public:
    // Called by the producer to decide how much more to queue.
    uint32_t size() const noexcept {
        const auto w = write_.load(std::memory_order_relaxed);
        const auto r = read_.load(std::memory_order_acquire);
        return w - r;
    }

    bool push(const int16_t* src, uint32_t count) noexcept {
        const auto w = write_.load(std::memory_order_relaxed);
        const auto r = read_.load(std::memory_order_acquire);
        if (count > Capacity - (w - r)) return false;
        for (uint32_t i = 0; i < count; ++i) samples_[(w + i) & (Capacity - 1)] = src[i];
        write_.store(w + count, std::memory_order_release);
        return true;
    }

    uint32_t pop(int16_t* dst, uint32_t count, bool exact = false) noexcept {
        const auto r = read_.load(std::memory_order_relaxed);
        const auto available = write_.load(std::memory_order_acquire) - r;
        if (count > available) {
            if (exact) return 0;
            count = available;
        }
        for (uint32_t i = 0; i < count; ++i) dst[i] = samples_[(r + i) & (Capacity - 1)];
        read_.store(r + count, std::memory_order_release);
        return count;
    }

    // Both endpoints must be stopped.
    void clear() noexcept {
        read_.store(0, std::memory_order_relaxed);
        write_.store(0, std::memory_order_relaxed);
    }
private:
    std::array<int16_t, Capacity> samples_{};
    std::atomic<uint32_t> read_{0};
    std::atomic<uint32_t> write_{0};
};
