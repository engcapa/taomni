#include "qa_surface_command.h"

#include <cstring>

int main() {
  constexpr uint8_t wire[] = {'C', 7, 31, 3, 243, 1, 0, 0, 1, 2, 3, 4};
  qa::Command cmd{};
  std::memcpy(&cmd, wire, sizeof(cmd));
  if (!cmd.Valid() || cmd.tab != 7 || cmd.x != 799 || cmd.y != 499 ||
      cmd.epoch != 0x04030201) return 1;
  ++cmd.x;
  if (cmd.Valid()) return 2;
  cmd = {'T', 1, 0, 0, 0x4e2d, 1};
  if (!cmd.Valid()) return 3;
  cmd.detail = 0xd800;
  if (cmd.Valid()) return 4;
  cmd = {'G', 1, 0, 0, 2, 3};
  if (!cmd.Valid()) return 5;
  ++cmd.detail;
  if (cmd.Valid()) return 6;
  cmd = {'X', 1, 0, 0, 0, 0};
  if (cmd.Valid()) return 7;
  cmd = {'Q', 1, 0, 0, 0, 1};
  if (cmd.Valid()) return 8;
  cmd = {'P', 1, 0, 0, 0, 1};
  if (cmd.Valid()) return 9;
  return 0;
}
