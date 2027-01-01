#pragma once

#include <string_view>

namespace qa {

// Check the launch intent before the browser may create the process. The
// observer separately checks real tokens, LPAC, process history and modules.
constexpr bool AllowedChild(std::string_view type, std::string_view service,
                            std::string_view sandbox) {
  if (type == "gpu-process" || type == "renderer") {
    return service.empty() && sandbox.empty();
  }
  if (type != "utility") return false;
  if (service == "network.mojom.NetworkService") return sandbox == "network";
  return service == "storage.mojom.StorageService" && sandbox == "service";
}

// Labels for refused utility launches only. Never forward an unreviewed
// subtype, a command line or a handle into the supervisor's event stream.
struct RefusedService {
  std::string_view name;
  const char* event;
};

inline constexpr RefusedService kRefusedServices[] = {
    {"audio.mojom.AudioService", "launch other-audio"},
    {"network.mojom.ProxyResolverFactory", "launch other-proxy"},
    {"proxy_resolver.mojom.ProxyResolverFactory", "launch other-proxy"},
    {"data_decoder.mojom.DataDecoderService", "launch other-decoder"},
    {"video_capture.mojom.VideoCaptureService", "launch other-video"},
    {"tracing.mojom.TracingService", "launch other-tracing"},
    {"device.mojom.DeviceService", "launch other-device"},
    {"resource_broker.mojom.ResourceBrokerService", "launch other-resource-broker"},
    {"proxy_resolver.mojom.SystemProxyResolver", "launch other-system-proxy"},
    {"chrome.mojom.ProcessorMetrics", "launch other-metrics"},
    {"chrome.mojom.UtilWin", "launch other-windows"},
    {"chrome.mojom.UtilReadIcon", "launch other-icon"},
    {"chrome.mojom.FileUtilService", "launch other-file"},
    {"quarantine.mojom.Quarantine", "launch other-quarantine"},
    {"device_signals.mojom.SystemSignalsService", "launch other-signals"},
    {"patch.mojom.FilePatcher", "launch other-patch"},
    {"unzip.mojom.Unzipper", "launch other-unzip"},
    {"printing.mojom.PrintingService", "launch other-print"},
    {"printing.mojom.PrintCompositor", "launch other-compositor"},
    {"cert_verifier.mojom.CertVerifierServiceFactory", "launch other-cert-verifier"},
    {"on_device_model.mojom.OnDeviceModelService", "launch other-model"},
    {"media.mojom.MediaFoundationServiceBroker", "launch other-media"},
    {"shape_detection.mojom.ShapeDetectionService", "launch other-shape"},
    {"screen_ai.mojom.ScreenAIServiceFactory", "launch other-screen"},
    {"passage_embeddings.mojom.PassageEmbeddingsService", "launch other-embeddings"},
    {"webnn.mojom.WebNNCompilerService", "launch other-compiler"},
};

constexpr const char* RefusedServiceEvent(std::string_view name) {
  for (const auto& entry : kRefusedServices) {
    if (name == entry.name) {
      return entry.event;
    }
  }
  return "launch other-utility";
}

}  // namespace qa
