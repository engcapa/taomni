// Validate the complete Iris blank protocol at the CEF-free relay.
// The controller must still independently authenticate and sample CEF.
#pragma once

#include "../channel.h"

namespace qa::iris {
class Relay {
 public:
  bool command(std::string_view value) {
    if (state_ == State::Launching && ready() && value == "H") {
      state_ = State::Lock;
    } else if (state_ == State::Locked && value == "F") {
      state_ = State::Enable;
    } else if (state_ == State::Ready && count_ < 3 && value == "H") {
      state_ = State::Paint;
    } else if (state_ == State::Ready && count_ == 3 && value == "Q") {
      state_ = State::Close;
    } else {
      return false;
    }
    return true;
  }

  bool event(std::string_view value) {
    switch (state_) {
      case State::Bootstrap:
        return advance(value, "bootstrap 158.0.7+g8900448+chromium-158.0.8127.108", State::Launching);
      case State::Launching:
        if (value == "launch renderer") return ++renderers_ <= 3;
        if (value == "launch zygote") return once(zygote_);
        if (value == "launch gpu") return once(gpu_);
        if (value == "launch network") return once(network_);
        if (value == "launch storage") return once(storage_);
        if (value == "created") return once(created_);
        return value == "loaded-blank" && created_ && once(loaded_);
      case State::Lock: return advance(value, "browser-locked", State::Locked);
      case State::Enable: return advance(value, "frame-enabled", State::Size);
      case State::Size: return advance(value, "view-size 800 500", State::Blank);
      case State::Blank: return advance(value, "blank", State::Ready);
      case State::Paint:
        return advance(value, count_ == 1 ? "paint 800 500" : "paint 832 500", State::Ack);
      case State::Ack:
        if (!advance(value, "heartbeat", State::Ready)) return false;
        ++count_;
        return true;
      case State::Close: return advance(value, "closed", State::Shutdown);
      case State::Shutdown: return advance(value, "shutdown", State::Finished);
      default: return false;
    }
  }

  bool finished() const { return state_ == State::Finished; }

 private:
  enum class State { Bootstrap, Launching, Lock, Locked, Enable, Size, Blank, Ready,
                     Paint, Ack, Close, Shutdown, Finished };
  bool ready() const {
    return zygote_ && gpu_ && network_ && storage_ && loaded_ && renderers_ == 3;
  }
  static bool once(bool& seen) {
    if (seen) return false;
    seen = true;
    return true;
  }
  bool advance(std::string_view value, std::string_view expected, State next) {
    if (value != expected) return false;
    state_ = next;
    return true;
  }

  State state_ = State::Bootstrap;
  int count_ = 0, renderers_ = 0;
  bool zygote_ = false, gpu_ = false, network_ = false, storage_ = false;
  bool created_ = false, loaded_ = false;
};
}  // namespace qa::iris
