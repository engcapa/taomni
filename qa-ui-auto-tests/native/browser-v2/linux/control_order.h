// Linux C control. All traffic has already passed the per-packet peer,
// session and sequence checks in Channel. This is an additional restriction
// on the authenticated peer, never proof of a healthy sandbox.
#pragma once

#include "launch_counts.h"

#include <string_view>

namespace qa {
class ControlOrder {
 public:
  explicit ControlOrder(bool blank_only = false) : blank_only_(blank_only) {}

  bool command(std::string_view value) {
    if (waiting_) return reject();
    if (value == "ping") {
      if (!((stage_ == Stage::Blank && replies_ < 3) || stage_ == Stage::Script)) {
        return reject();
      }
      waiting_ = true;
      return true;
    }
    if (!blank_only_ && value == "fixture" && stage_ == Stage::Blank && replies_ == 3 &&
        !launches_.refused()) {
      stage_ = Stage::Loading;
      return true;
    }
    // Empty controls and withholding the page both end with a clean close.
    if (value == "close" && (stage_ == Stage::Blank || stage_ == Stage::Observed)) {
      stage_ = Stage::Closing;
      return true;
    }
    return reject();
  }

  bool event(std::string_view value) {
    if (waiting_) {
      if (!launches_.accept(value)) return reject();
      if (stage_ == Stage::Script && launches_.refused()) return reject();
      waiting_ = false;
      ++replies_;
      if (stage_ == Stage::Script) stage_ = Stage::Observed;
      return true;
    }
    if (value == "initialized" && stage_ == Stage::Connected) stage_ = Stage::Initialized;
    else if (value == "blank" && stage_ == Stage::Initialized) stage_ = Stage::Blank;
    else if (value == "script" && stage_ == Stage::Loading) stage_ = Stage::Script;
    else if (value == "stopped" && stage_ == Stage::Closing) stage_ = Stage::Stopped;
    else return reject();
    return true;
  }

  bool closing() const { return stage_ == Stage::Closing; }
  bool stopped() const { return stage_ == Stage::Stopped; }

 private:
  enum class Stage { Connected, Initialized, Blank, Loading, Script, Observed, Closing, Stopped, Rejected };
  Stage stage_ = Stage::Connected;
  const bool blank_only_;
  bool waiting_ = false;
  unsigned replies_ = 0;
  ReportedLaunches launches_;

  bool reject() {
    stage_ = Stage::Rejected;
    waiting_ = false;
    return false;
  }
};
}  // namespace qa
