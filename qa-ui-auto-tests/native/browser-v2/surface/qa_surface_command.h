#pragma once

#include <cstdint>

namespace qa {

// Little-endian x64. Only bounded scalar values cross the supervisor pipe.
// Neither web addresses nor file names are accepted on this channel.
struct Command {
  uint8_t action;
  uint8_t tab;
  uint16_t x;
  uint16_t y;
  uint16_t detail;
  uint32_t epoch;

  bool Valid() const {
    if (tab == 0 || epoch == 0) return false;
    switch (action) {
      case 'N': case 'J': case 'A': case 'X': case 'B': case 'F': case 'R':
      case 'S': case 'H': case 'V': case 'D': case 'U':
        return !x && !y && !detail;
      case 'G':
        return !x && !y && detail >= 1 && detail <= 2;
      case 'C': case 'M':
        return x < 800 && y < 500 && !detail;
      case 'L':
        return x < 800 && y < 500 && (detail == 1 || detail == 2);
      case 'K':
        return !x && !y && (detail == 8 || detail == 13 || detail == 46 ||
                             (detail >= 35 && detail <= 40));
      case 'T':
        return !x && !y && detail >= 32 && detail != 127 &&
               (detail < 0xd800 || detail > 0xdfff);
      case 'P':
        return !x && !y && detail;
      default:
        return false;
    }
  }
};
static_assert(sizeof(Command) == 12);

}  // namespace qa
