// Independent Metal control. Never open a window, load CEF or capture a display.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>

#include <array>
#include <cstdio>
#include <cstring>

namespace {
constexpr NSUInteger kWidth = 800, kHeight = 500;
constexpr unsigned kPixels = kWidth * kHeight;
constexpr NSUInteger kStride = (kWidth * 4 + 255) & ~NSUInteger{255};

bool Draw(id<MTLCommandQueue> queue, id<MTLTexture> target, id<MTLBuffer> staging,
          MTLClearColor color, std::array<unsigned char, 4> pixel) {
  auto pass = [MTLRenderPassDescriptor renderPassDescriptor];
  auto attachment = pass.colorAttachments[0];
  attachment.texture = target;
  attachment.loadAction = MTLLoadActionClear;
  attachment.storeAction = MTLStoreActionStore;
  attachment.clearColor = color;
  id<MTLCommandBuffer> commands = [queue commandBuffer];
  auto render = [commands renderCommandEncoderWithDescriptor:pass];
  if (!render) return false;
  [render endEncoding];
  auto copy = [commands blitCommandEncoder];
  if (!copy) return false;
  [copy copyFromTexture:target sourceSlice:0 sourceLevel:0
           sourceOrigin:MTLOriginMake(0, 0, 0) sourceSize:MTLSizeMake(kWidth, kHeight, 1)
               toBuffer:staging destinationOffset:0 destinationBytesPerRow:kStride
     destinationBytesPerImage:kStride * kHeight];
  [copy endEncoding];
  [commands commit];
  [commands waitUntilCompleted];
  if (commands.status != MTLCommandBufferStatusCompleted) return false;
  const auto* bytes = static_cast<const unsigned char*>(staging.contents);
  if (!bytes) return false;
  for (NSUInteger y = 0; y < kHeight; ++y) {
    for (NSUInteger x = 0; x < kWidth; ++x) {
      if (std::memcmp(bytes + y * kStride + x * 4, pixel.data(), 4)) return false;
    }
  }
  return true;
}

int Report(NSArray<id<MTLDevice>>* devices, id<MTLDevice> device, const char* step) {
  const bool passed = std::strcmp(step, "complete") == 0;
  const bool red = passed || std::strcmp(step, "white") == 0;
  const bool mac2 = [device supportsFamily:MTLGPUFamilyMac2];
  const char* kind = [device.name containsString:@"Intel"] ? "intel" :
                     [device.name containsString:@"AMD"] ? "amd" :
                     [device.name containsString:@"Paravirtual"] ? "paravirtual" :
                     [device.name containsString:@"Apple"] ? "apple" : "other";
  std::printf("{\"mac2\":%s,\"kind\":\"%s\",\"deviceCount\":%lu,\"registryId\":%llu,\"step\":\"%s\","
              "\"readbackPassed\":%s,\"redPixels\":%u,\"whitePixels\":%u}\n",
              mac2 ? "true" : "false", kind, static_cast<unsigned long>(devices.count),
              static_cast<unsigned long long>(device.registryID), step, passed ? "true" : "false",
              red ? kPixels : 0, passed ? kPixels : 0);
  return passed ? 0 : 1;
}
}  // namespace

int main() {
  @autoreleasepool {
    auto device = MTLCreateSystemDefaultDevice();
    auto devices = MTLCopyAllDevices();
    if (!device || !devices.count) return Report(devices, device, "no-metal-device");
    auto queue = [device newCommandQueue];
    auto desc = [MTLTextureDescriptor
        texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
                                     width:kWidth height:kHeight mipmapped:NO];
    desc.usage = MTLTextureUsageRenderTarget;
    desc.storageMode = MTLStorageModePrivate;
    auto target = [device newTextureWithDescriptor:desc];
    auto staging = [device newBufferWithLength:kStride * kHeight options:MTLResourceStorageModeShared];
    if (!queue || !target || !staging) return Report(devices, device, "allocation");
    if (!Draw(queue, target, staging, MTLClearColorMake(1, 0, 0, 1), {0, 0, 255, 255}))
      return Report(devices, device, "red");
    if (!Draw(queue, target, staging, MTLClearColorMake(1, 1, 1, 1), {255, 255, 255, 255}))
      return Report(devices, device, "white");
    return Report(devices, device, "complete");
  }
}
