"""Reviewed labels for diagnostic events that must always abort the run."""

NETWORK = "network.mojom.NetworkService"
STORAGE = "storage.mojom.StorageService"
# Mirror qa_services.h. A test reconciles both vocabularies. Retain the
# original proxy alias for older candidate images and receipts.
REFUSED_SERVICES = {
    "audio.mojom.AudioService": "audio",
    "network.mojom.ProxyResolverFactory": "proxy",
    "proxy_resolver.mojom.ProxyResolverFactory": "proxy",
    "data_decoder.mojom.DataDecoderService": "decoder",
    "video_capture.mojom.VideoCaptureService": "video",
    "tracing.mojom.TracingService": "tracing",
    "device.mojom.DeviceService": "device",
    "resource_broker.mojom.ResourceBrokerService": "resource-broker",
    "proxy_resolver.mojom.SystemProxyResolver": "system-proxy",
    "chrome.mojom.ProcessorMetrics": "metrics",
    "chrome.mojom.UtilWin": "windows",
    "chrome.mojom.UtilReadIcon": "icon",
    "chrome.mojom.FileUtilService": "file",
    "quarantine.mojom.Quarantine": "quarantine",
    "device_signals.mojom.SystemSignalsService": "signals",
    "patch.mojom.FilePatcher": "patch",
    "unzip.mojom.Unzipper": "unzip",
    "printing.mojom.PrintingService": "print",
    "printing.mojom.PrintCompositor": "compositor",
    "cert_verifier.mojom.CertVerifierServiceFactory": "cert-verifier",
    "on_device_model.mojom.OnDeviceModelService": "model",
    "media.mojom.MediaFoundationServiceBroker": "media",
    "shape_detection.mojom.ShapeDetectionService": "shape",
    "screen_ai.mojom.ScreenAIServiceFactory": "screen",
    "passage_embeddings.mojom.PassageEmbeddingsService": "embeddings",
    "webnn.mojom.WebNNCompilerService": "compiler",
}
DIAGNOSTIC_SERVICES = frozenset({NETWORK, STORAGE, *REFUSED_SERVICES})
UNKNOWN_LAUNCHES = frozenset({"launch other", "launch other-utility", "launch other-unknown"} | {
    "launch other-" + label for label in REFUSED_SERVICES.values()
})
