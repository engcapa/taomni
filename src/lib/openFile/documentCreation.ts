import { pluginFrontendStatus, usePluginFrontendStore, type PluginFrontendState } from "../../stores/pluginFrontendStore";
import { installPluginFrontendHost } from "../pluginFrontendHost";
import { loadPluginFrontend } from "../pluginLoader";
import { officialDocumentFormats } from "./documentFormats";

export const officeFileTypes = [
  { extension: "docx", zh: "Word 文档", en: "Word document" },
  { extension: "xlsx", zh: "Excel 工作簿", en: "Excel workbook" },
  { extension: "pptx", zh: "PowerPoint 演示文稿", en: "PowerPoint presentation" },
  { extension: "pdf", zh: "PDF 文档", en: "PDF document" },
  { extension: "vsdx", zh: "Visio 绘图", en: "Visio drawing" },
  { extension: "drawio", zh: "draw.io 绘图", en: "draw.io diagram" },
  { extension: "mppx", zh: "Project 项目", en: "Project schedule" },
  { extension: "png", zh: "PNG 图片", en: "PNG image" },
  { extension: "jpg", zh: "JPEG 图片", en: "JPEG image" },
] as const;

export type OfficeCreateExtension = (typeof officeFileTypes)[number]["extension"];
type Label = (zh: string, en: string) => string;

export function officeCreationUnavailable(extension: OfficeCreateExtension, state: PluginFrontendState, label: Label): string | null {
  const { slug, name } = officialDocumentFormats.get(extension)!;
  const record = state.records[slug];
  const status = pluginFrontendStatus(state, slug);
  if (status === "failed") {
    return label("无法读取模块状态。", "Could not read module status.");
  }
  if (status !== "ready") {
    return label("正在读取模块状态…", "Checking module status…");
  }
  if (!record?.manifest) {
    return label(`请在模块商店安装 ${name}。`, `Install ${name} from the module store.`);
  }
  if (record.lifecycle !== "enabled" || !record.manifest.permissions.includes("fs.readUserFile")) {
    return label(`请在模块商店启用 ${name}。`, `Enable ${name} in the module store.`);
  }
  if (!record.manifest.document?.extensions.includes(extension)) {
    return label(`请在模块商店更新 ${name}。`, `Update ${name} in the module store.`);
  }
  return null;
}

export async function createOfficeDocument(extension: OfficeCreateExtension, label: Label): Promise<Uint8Array> {
  const { slug, name } = officialDocumentFormats.get(extension)!;
  // Empty document workspaces have no viewer to subscribe to the registry.
  // Subscribe for the duration of this request, including any superseding read.
  const store = usePluginFrontendStore;
  if (pluginFrontendStatus(store.getState(), slug) !== "ready") {
    const detach = store.getState().attach(slug);
    try {
      await store.getState().refresh(slug);
      if (pluginFrontendStatus(store.getState(), slug) === "loading") {
        await new Promise<void>((resolve) => {
          const stop = store.subscribe((next) => {
            const status = pluginFrontendStatus(next, slug);
            if (status !== "ready" && status !== "failed") return;
            stop();
            resolve();
          });
        });
      }
    } finally {
      detach();
    }
  }
  const state = store.getState();
  const unavailable = officeCreationUnavailable(extension, state, label);
  if (unavailable) throw new Error(unavailable);
  const { manifest } = state.records[slug];
  const epoch = state.epochs[slug] ?? 0;
  const ensureCurrent = () => {
    const current = usePluginFrontendStore.getState();
    if ((current.epochs[slug] ?? 0) !== epoch || current.records[slug]?.manifest?.version !== manifest!.version
      || officeCreationUnavailable(extension, current, label)) {
      throw new Error(label("模块状态已改变，请重试。", "The module changed. Try again."));
    }
  };
  installPluginFrontendHost();
  const renderer = await loadPluginFrontend(manifest!, undefined, `create-${epoch}`);
  ensureCurrent();
  if (typeof renderer.createDocument !== "function") {
    throw new Error(label(`请更新 ${name}，以生成此格式。`, `Update ${name} to create files in this format.`));
  }
  const bytes: unknown = await renderer.createDocument(extension);
  ensureCurrent();
  if (!(bytes instanceof Uint8Array) || !bytes.byteLength || bytes.byteLength > 4 * 1024 * 1024) {
    throw new Error(label("模块未生成有效的文件内容。", "The module did not return valid file content."));
  }
  return bytes;
}
