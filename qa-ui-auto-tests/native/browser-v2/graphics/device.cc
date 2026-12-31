// Hardware-only graphics control for Windows. No CEF, window, display
// capture, package access or software fallback. Report no device identity.
#include <windows.h>
#include <d3d11.h>
#include <dxgi.h>
#include <wrl/client.h>

#include <array>
#include <cstdint>
#include <cstdio>
#include <cstring>

using Microsoft::WRL::ComPtr;

namespace {
constexpr UINT kWidth = 800;
constexpr UINT kHeight = 500;
constexpr UINT kRow = kWidth * 4;

int Failure(const char* step, HRESULT code) {
  std::printf("{\"passed\":false,\"step\":\"%s\",\"hr\":\"0x%08lX\"}\n",
              step, static_cast<unsigned long>(code));
  return 1;
}

bool Match(const D3D11_MAPPED_SUBRESOURCE& data, const std::array<uint8_t, 4>& expected) {
  if (!data.pData || data.RowPitch < kRow) return false;
  auto bytes = static_cast<const uint8_t*>(data.pData);
  for (UINT row = 0; row < kHeight; ++row) {
    for (UINT column = 0; column < kWidth; ++column) {
      if (std::memcmp(bytes + row * data.RowPitch + column * 4, expected.data(), 4)) return false;
    }
  }
  return true;
}
}  // namespace

int main() {
  ComPtr<ID3D11Device> device;
  ComPtr<ID3D11DeviceContext> commands;
  D3D_FEATURE_LEVEL level{};
  const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0,
                                      D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0};
  HRESULT result = D3D11CreateDevice(nullptr, D3D_DRIVER_TYPE_HARDWARE, nullptr,
      D3D11_CREATE_DEVICE_BGRA_SUPPORT, levels, ARRAYSIZE(levels), D3D11_SDK_VERSION,
      &device, &level, &commands);
  if (FAILED(result)) return Failure("hardware", result);

  ComPtr<IDXGIDevice> dxgi;
  ComPtr<IDXGIAdapter> base;
  ComPtr<IDXGIAdapter1> adapter;
  DXGI_ADAPTER_DESC1 info{};
  if (FAILED(result = device.As(&dxgi)) ||
      FAILED(result = dxgi->GetAdapter(&base)) ||
      FAILED(result = base.As(&adapter)) ||
      FAILED(result = adapter->GetDesc1(&info))) return Failure("adapter", result);
  if (info.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) return Failure("software", E_FAIL);

  D3D11_TEXTURE2D_DESC desc{};
  desc.Width = kWidth;
  desc.Height = kHeight;
  desc.MipLevels = desc.ArraySize = desc.SampleDesc.Count = 1;
  desc.Format = DXGI_FORMAT_B8G8R8A8_UNORM;
  desc.Usage = D3D11_USAGE_DEFAULT;
  desc.BindFlags = D3D11_BIND_RENDER_TARGET;
  ComPtr<ID3D11Texture2D> image, staging;
  ComPtr<ID3D11RenderTargetView> target;
  if (FAILED(result = device->CreateTexture2D(&desc, nullptr, &image)) ||
      FAILED(result = device->CreateRenderTargetView(image.Get(), nullptr, &target)))
    return Failure("render-target", result);
  desc.Usage = D3D11_USAGE_STAGING;
  desc.BindFlags = 0;
  desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
  if (FAILED(result = device->CreateTexture2D(&desc, nullptr, &staging)))
    return Failure("readback-buffer", result);

  // A red pass catches channel swaps and a white pass catches stale content.
  for (int white = 0; white <= 1; ++white) {
    const float component = white ? 1.f : 0.f;
    const float rgba[] = {1.f, component, component, 1.f};
    commands->ClearRenderTargetView(target.Get(), rgba);
    commands->CopyResource(staging.Get(), image.Get());
    D3D11_MAPPED_SUBRESOURCE data{};
    result = commands->Map(staging.Get(), 0, D3D11_MAP_READ, 0, &data);
    if (FAILED(result)) return Failure("readback", result);
    const uint8_t value = white ? 255 : 0;
    bool verified = Match(data, {value, value, 255, 255});
    commands->Unmap(staging.Get(), 0);
    if (!verified) return Failure("pixels", E_FAIL);
  }
  result = device->GetDeviceRemovedReason();
  if (FAILED(result)) return Failure("device-lost", result);
  std::printf("{\"passed\":true,\"hardware\":true,\"featureLevel\":\"0x%04x\","
              "\"pixelsPerFrame\":400000,\"frames\":2,\"cefLaunched\":false}\n",
              static_cast<unsigned>(level));
  return 0;
}
