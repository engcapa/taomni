// The loader must resolve this inert sibling before any executable code runs.
extern "C" __declspec(dllexport) int TaomniLoaderMarker() {
  return 158;
}
