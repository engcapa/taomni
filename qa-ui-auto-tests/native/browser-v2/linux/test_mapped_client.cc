// Inert calibration only. DT_NEEDED pulls in both graphics objects.
// No API is called and the program never shares a launch with CEF.
#include <unistd.h>

#include <cstring>

int main() {
  char token[5];
  if (read(STDIN_FILENO, token, sizeof(token)) != 5 || std::memcmp(token, "ready", 5) ||
      write(STDOUT_FILENO, token, sizeof(token)) != 5) return 1;
  return read(STDIN_FILENO, token, 1) == 0 ? 0 : 2;
}
