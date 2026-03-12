<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";
import iconUrl from "./assets/icon.png";

type FileStatus = "pending" | "exporting" | "done" | "error";

interface TxtFile {
  archiveIndex: number;
  name: string;
  status: FileStatus;
  progress: number;
  total: number;
  successCount: number;
}

interface ZipTxtFile {
  archive_index: number;
  name: string;
  total: number;
}

interface QrProgress {
  file_index: number;
  completed: number;
  total: number;
  success_count: number;
}

interface FileStatusEvent {
  file_index: number;
  total: number;
  success_count: number;
}

interface ExportSummary {
  total_success: number;
  failed_files: number;
  total_files: number;
}

const isInspecting = ref(false);
const isExporting = ref(false);
const isWindowMaximized = ref(false);
const statusMessage = ref("请选择一个 ZIP 压缩包开始处理。");
const zipPath = ref("");
const exportOutputDir = ref("");
const txtFiles = ref<TxtFile[]>([]);
const exportingTxtIndex = ref(-1);
const selectedFileIndex = ref<number | null>(null);
const lastExportSummary = ref<ExportSummary | null>(null);

const basename = (input: string) => {
  if (!input) return "";
  const sep = input.includes("\\") ? "\\" : "/";
  return input.split(sep).pop() ?? input;
};

const zipFileName = computed(() => basename(zipPath.value));
const outputDirName = computed(() => basename(exportOutputDir.value));
const hasFiles = computed(() => txtFiles.value.length > 0);
const totalLinks = computed(() => txtFiles.value.reduce((sum, file) => sum + file.total, 0));
const completedLinks = computed(() => txtFiles.value.reduce((sum, file) => sum + file.progress, 0));
const successfulLinks = computed(() => txtFiles.value.reduce((sum, file) => sum + file.successCount, 0));
const failedLinks = computed(() => Math.max(completedLinks.value - successfulLinks.value, 0));
const overallPercent = computed(() => {
  if (totalLinks.value === 0) return 0;
  return Math.round((completedLinks.value / totalLinks.value) * 100);
});
const doneFiles = computed(() => txtFiles.value.filter((file) => file.status === "done").length);
const errorFiles = computed(() => txtFiles.value.filter((file) => file.status === "error").length);
const pendingFiles = computed(() => txtFiles.value.filter((file) => file.status === "pending").length);
const exportingFiles = computed(() => txtFiles.value.filter((file) => file.status === "exporting").length);
const canExport = computed(() => hasFiles.value && !isInspecting.value && !isExporting.value);

const activeFocusIndex = computed(() => {
  if (isExporting.value && exportingTxtIndex.value >= 0) {
    return exportingTxtIndex.value;
  }

  if (
    selectedFileIndex.value !== null &&
    selectedFileIndex.value >= 0 &&
    selectedFileIndex.value < txtFiles.value.length
  ) {
    return selectedFileIndex.value;
  }

  return txtFiles.value.length > 0 ? 0 : -1;
});

const focusFile = computed(() => {
  if (activeFocusIndex.value < 0) return null;
  return txtFiles.value[activeFocusIndex.value] ?? null;
});

const focusPercent = computed(() => {
  if (!focusFile.value || focusFile.value.total === 0) return 0;
  return Math.round((focusFile.value.progress / focusFile.value.total) * 100);
});

const stageMeta = computed(() => {
  if (isInspecting.value) {
    return {
      label: "Parsing",
      title: "正在解析 ZIP 结构",
      detail: "读取压缩包中的 TXT 文件并统计链接数量。",
      tone: "info",
    };
  }

  if (isExporting.value) {
    return {
      label: "Live",
      title: "导出进行中",
      detail: "导出逻辑保持原样，当前仅在同步展示实时进度与状态。",
      tone: "info",
    };
  }

  if (lastExportSummary.value) {
    if (lastExportSummary.value.failed_files > 0) {
      return {
        label: "Review",
        title: "导出完成，存在未完整文件",
        detail: "可查看右侧队列中标记为异常的条目并重新选择 ZIP 再执行。",
        tone: "warn",
      };
    }

    return {
      label: "Complete",
      title: "导出已全部完成",
      detail: "所有 TXT 文件均已处理完毕，可直接开始下一批 ZIP。",
      tone: "success",
    };
  }

  if (hasFiles.value) {
    return {
      label: "Ready",
      title: "导出资源已就绪",
      detail: "ZIP 已解析完成，可以选择导出目录并启动全部导出。",
      tone: "neutral",
    };
  }

  return {
    label: "Idle",
    title: "等待载入 ZIP 压缩包",
    detail: "",
    tone: "neutral",
  };
});

const summaryTitle = computed(() => {
  if (isExporting.value) {
    return `正在处理 ${doneFiles.value + errorFiles.value + exportingFiles.value} / ${txtFiles.value.length} 个文件`;
  }

  if (lastExportSummary.value) {
    return lastExportSummary.value.failed_files > 0
      ? `共成功生成 ${lastExportSummary.value.total_success} 张二维码`
      : `全部文件已完成，共生成 ${lastExportSummary.value.total_success} 张二维码`;
  }

  if (hasFiles.value) {
    return `已解析 ${txtFiles.value.length} 个 TXT 文件，共 ${totalLinks.value} 条链接`;
  }

  return "尚未载入可处理文件";
});

const summaryDetail = computed(() => {
  if (isExporting.value) {
    return "导出过程中请勿关闭程序或电脑，队列会按当前顺序持续刷新。";
  }

  if (lastExportSummary.value) {
    if (lastExportSummary.value.failed_files > 0) {
      return `${lastExportSummary.value.failed_files} 个文件未完整导出，输出目录：${
        outputDirName.value || "未记录"
      }`;
    }

    return `输出目录：${outputDirName.value || "未记录"}，可以继续切换新的 ZIP。`;
  }

  if (hasFiles.value) {
    return "选择导出目录后会保留当前最优导出性能与原有生成顺序。";
  }

  return "点击上传文件选择一个 ZIP 压缩包，仅支持单次处理一个 ZIP。";
});

const workspacePill = computed(() => {
  if (zipPath.value) return zipPath.value;
  return "等待导入ZIP文件";
});

const appWindow = getCurrentWindow();

let cachedIconBytes: number[] | null = null;

const getIconBytes = async (): Promise<number[]> => {
  if (cachedIconBytes) return cachedIconBytes;

  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = reject;
      el.src = iconUrl;
    });

    const canvas = document.createElement("canvas");
    canvas.width = img.width;
    canvas.height = img.height;
    const ctx = canvas.getContext("2d");

    if (!ctx) return [];

    ctx.drawImage(img, 0, 0);
    const dataUrl = canvas.toDataURL("image/png");
    const base64 = dataUrl.split(",")[1];
    const binaryString = window.atob(base64);
    const bytes = new Uint8Array(binaryString.length);

    for (let i = 0; i < binaryString.length; i++) {
      bytes[i] = binaryString.charCodeAt(i);
    }

    cachedIconBytes = Array.from(bytes);
    return cachedIconBytes;
  } catch (error) {
    console.error("Failed to extract icon bytes", error);
    return [];
  }
};

const resetQueueState = () => {
  txtFiles.value.forEach((file) => {
    file.status = "pending";
    file.progress = 0;
    file.successCount = 0;
  });
  exportingTxtIndex.value = -1;
};

const handleSelectZip = async () => {
  if (isExporting.value || isInspecting.value) return;

  const selectedPath = await open({
    multiple: false,
    filters: [
      {
        name: "Zip files",
        extensions: ["zip"],
      },
    ],
  });

  if (!selectedPath || typeof selectedPath !== "string") return;

  isInspecting.value = true;
  zipPath.value = selectedPath;
  exportOutputDir.value = "";
  txtFiles.value = [];
  selectedFileIndex.value = null;
  lastExportSummary.value = null;
  statusMessage.value = "正在读取 ZIP 文件并统计可导出的 TXT 列表...";

  try {
    const parsedTxtFiles = await invoke<ZipTxtFile[]>("inspect_zip", {
      zipPath: selectedPath,
    });

    if (parsedTxtFiles.length === 0) {
      statusMessage.value = "ZIP 中未发现包含链接的 TXT 文本文件。";
      return;
    }

    txtFiles.value = parsedTxtFiles.map((file) => ({
      archiveIndex: file.archive_index,
      name: file.name,
      status: "pending",
      progress: 0,
      total: file.total,
      successCount: 0,
    }));

    selectedFileIndex.value = 0;
    statusMessage.value = `解析完成，共发现 ${parsedTxtFiles.length} 个 TXT 文件，合计 ${totalLinks.value} 条链接。`;
  } catch (error) {
    console.error(error);
    statusMessage.value = "解析 ZIP 文件失败，请检查压缩包是否可用。";
  } finally {
    isInspecting.value = false;
  }
};

const handleExport = async () => {
  if (!canExport.value) return;

  const selectedPath = await open({
    directory: true,
    multiple: false,
    title: "选择导出目录",
  });

  if (!selectedPath || typeof selectedPath !== "string") {
    statusMessage.value = "已取消导出目录选择。";
    return;
  }

  isExporting.value = true;
  exportOutputDir.value = selectedPath;
  lastExportSummary.value = null;
  selectedFileIndex.value = 0;
  resetQueueState();
  statusMessage.value = "正在导出二维码，请保持程序运行。";

  const iconBytes = await getIconBytes();

  const unlistenProgress: UnlistenFn = await listen<QrProgress>("qr-progress", (event) => {
    const { file_index, completed, success_count } = event.payload;
    if (file_index >= 0 && file_index < txtFiles.value.length) {
      txtFiles.value[file_index].progress = completed;
      txtFiles.value[file_index].successCount = success_count;
    }
  });

  const unlistenStart: UnlistenFn = await listen<FileStatusEvent>("qr-file-start", (event) => {
    const { file_index } = event.payload;
    if (file_index >= 0 && file_index < txtFiles.value.length) {
      exportingTxtIndex.value = file_index;
      selectedFileIndex.value = file_index;
      txtFiles.value[file_index].status = "exporting";
      txtFiles.value[file_index].progress = 0;
      txtFiles.value[file_index].successCount = 0;
    }
  });

  const unlistenFinished: UnlistenFn = await listen<FileStatusEvent>("qr-file-finished", (event) => {
    const { file_index, total, success_count } = event.payload;
    if (file_index >= 0 && file_index < txtFiles.value.length) {
      txtFiles.value[file_index].progress = total;
      txtFiles.value[file_index].successCount = success_count;
      txtFiles.value[file_index].status = success_count === total ? "done" : "error";
    }
  });

  try {
    const summary = await invoke<ExportSummary>("export_zip_qrs", {
      zipPath: zipPath.value,
      outputDir: selectedPath,
      files: txtFiles.value.map((file) => ({
        archive_index: file.archiveIndex,
        name: file.name,
        total: file.total,
      })),
      iconBytes: iconBytes.length > 0 ? iconBytes : null,
    });

    lastExportSummary.value = summary;
    if (summary.failed_files > 0) {
      statusMessage.value = `导出完成，成功生成 ${summary.total_success} 张二维码，${summary.failed_files} 个文件未完整导出。`;
    } else {
      statusMessage.value = `导出完成，共生成 ${summary.total_success} 张二维码。`;
    }
  } catch (error) {
    console.error("Rust side error generating QRs:", error);
    txtFiles.value.forEach((file) => {
      if (file.status === "exporting") {
        file.status = "error";
      }
    });
    statusMessage.value = "导出失败，请检查输出目录权限或 ZIP 内容。";
  } finally {
    unlistenProgress();
    unlistenStart();
    unlistenFinished();
    exportingTxtIndex.value = -1;
    isExporting.value = false;
  }
};

const handleFocusFile = (index: number) => {
  if (index < 0 || index >= txtFiles.value.length) return;
  selectedFileIndex.value = index;
};

const syncWindowState = async () => {
  try {
    isWindowMaximized.value = await appWindow.isMaximized();
  } catch (error) {
    console.error("Failed to sync window state", error);
  }
};

const handleWindowMinimize = async () => {
  try {
    await appWindow.minimize();
  } catch (error) {
    console.error("Failed to minimize window", error);
  }
};

const handleWindowToggleMaximize = async () => {
  try {
    await appWindow.toggleMaximize();
    await syncWindowState();
  } catch (error) {
    console.error("Failed to toggle maximize", error);
  }
};

const handleWindowClose = async () => {
  try {
    await appWindow.close();
  } catch (error) {
    console.error("Failed to close window", error);
  }
};

const statusToText = (status: FileStatus) => {
  switch (status) {
    case "pending":
      return "等待中";
    case "exporting":
      return "正在导出";
    case "done":
      return "已完成";
    case "error":
      return "部分失败";
    default:
      return "";
  }
};

onMounted(async () => {
  await syncWindowState();
  appWindow.onResized(async () => {
    await syncWindowState();
  });
});
</script>

<template>
  <main class="app-window" :class="{ 'is-maximized': isWindowMaximized }">
      <div class="ambient ambient-left" aria-hidden="true"></div>
      <div class="ambient ambient-right" aria-hidden="true"></div>

      <header
        class="toolbar"
        data-tauri-drag-region
      >
        <div class="traffic-lights" >
          <img :src="iconUrl" alt="logo" data-tauri-drag-region>
        </div>

        <div class="toolbar-pill" :title="workspacePill" data-tauri-drag-region>
          {{ workspacePill }}
        </div>

        <div class="window-controls">
          <button
            class="window-control"
            type="button"
            @click="handleWindowMinimize"
            aria-label="最小化窗口"
          >
            <span class="window-control__line"></span>
          </button>
          <button
            class="window-control"
            type="button"
            @click="handleWindowToggleMaximize"
            :aria-label="isWindowMaximized ? '还原窗口' : '最大化窗口'"
          >
            <span v-if="!isWindowMaximized" class="window-control__square"></span>
            <span v-else class="window-control__restore"></span>
          </button>
          <button class="window-control window-control--danger" type="button" @click="handleWindowClose" aria-label="关闭窗口">
            <span class="window-control__close"></span>
          </button>
        </div>
      </header>

      <div class="workspace">
        <section class="panel stage-panel">
          <div class="panel-head">
            <div>
              <p class="eyebrow"></p>
              <h3>上传文件</h3>
            </div>
          </div>

          <button
            class="drop-card"
            type="button"
            :disabled="isExporting || isInspecting"
            @click="handleSelectZip"
          >
            <div class="drop-icon">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                <path d="M12 16V5"></path>
                <path d="M7.5 9.5 12 5l4.5 4.5"></path>
                <path d="M4 16.5v1A2.5 2.5 0 0 0 6.5 20h11a2.5 2.5 0 0 0 2.5-2.5v-1"></path>
              </svg>
            </div>

            <div class="drop-copy">
              <h2>{{ zipFileName || "选择 ZIP 压缩包" }}</h2>
              <p>
                {{
                  zipFileName
                    ? "ZIP 已装载到当前工作区，可继续发起导出或重新切换文件。"
                    : "仅支持单次处理一个 ZIP，会自动解析其中包含链接的 TXT 文件。"
                }}
              </p>
            </div>
          </button>

          <div class="stats-grid">
            <article class="stat-card">
              <span class="stat-label">文本文件</span>
              <strong>{{ txtFiles.length }}</strong>
              <p>{{ hasFiles ? "已从压缩包解析出的 TXT 数量" : "等待解析 ZIP" }}</p>
            </article>
            <article class="stat-card">
              <span class="stat-label">链接总数</span>
              <strong>{{ totalLinks }}</strong>
              <p>{{ hasFiles ? "预计生成二维码总量" : "解析后会在这里展示" }}</p>
            </article>
            <article class="stat-card">
              <span class="stat-label">整体进度</span>
              <strong>{{ overallPercent }}%</strong>
              <p>{{ isExporting ? "当前导出实时刷新中" : "开始导出后持续同步" }}</p>
            </article>
          </div>

          <div class="insight-grid">
            <article class="insight-card">
              <span class="stat-label">状态</span>
              <h3>{{ summaryTitle }}</h3>
              <p>{{ summaryDetail }}</p>
            </article>

            <article class="insight-card focus-card">
              <span class="stat-label">当前焦点</span>
              <template v-if="focusFile">
                <h3>{{ focusFile.name }}</h3>
                <p>{{ statusToText(focusFile.status) }} · {{ focusFile.progress }} / {{ focusFile.total }}</p>
                <div class="mini-progress">
                  <span :style="{ width: `${focusPercent}%` }"></span>
                </div>
              </template>
              <template v-else>
                <h3>尚未选择文件</h3>
                <p>载入 ZIP 后，这里会展示当前文件的处理焦点。</p>
                <div class="mini-progress is-empty">
                  <span style="width: 0%"></span>
                </div>
              </template>
            </article>
          </div>

          <div v-if="isExporting" class="notice-banner">
            <div class="notice-mark">!</div>
            <div>
              <strong>导出过程中请勿关闭程序或电脑</strong>
              <p>强制退出可能导致部分图片缺失，建议等待当前任务全部结束。</p>
            </div>
          </div>

          <div class="status-strip">
            <span class="status-strip-title">{{ stageMeta.title }}</span>
            <span class="status-strip-copy">{{ stageMeta.detail }}</span>
          </div>
        </section>

        <section class="panel queue-panel">
          <div class="panel-head">
            <div>
              <p class="eyebrow"></p>
              <h3>导出队列</h3>
            </div>
            <button
              class="toolbar-button primary panel-export-button"
              type="button"
              :disabled="!canExport"
              @click="handleExport"
            >
              {{ isInspecting ? "解析中..." : isExporting ? "正在导出..." : "全部导出" }}
            </button>
          </div>

          <div class="queue-summary">
            <div class="queue-summary-head">
              <span>整体执行进度</span>
              <strong>{{ overallPercent }}%</strong>
            </div>
            <div class="queue-progress">
              <span :style="{ width: `${overallPercent}%` }"></span>
            </div>

            <div class="queue-meta">
              <article>
                <span>已完成文件</span>
                <strong>{{ doneFiles }}</strong>
              </article>
              <article>
                <span>异常文件</span>
                <strong>{{ errorFiles }}</strong>
              </article>
              <article>
                <span>等待文件</span>
                <strong>{{ pendingFiles }}</strong>
              </article>
            </div>
          </div>

          <div v-if="hasFiles" class="queue-list">
            <button
              v-for="(file, index) in txtFiles"
              :key="`${file.archiveIndex}-${file.name}`"
              class="queue-item"
              :class="[
                `is-${file.status}`,
                {
                  'is-selected': index === activeFocusIndex,
                },
              ]"
              type="button"
              @click="handleFocusFile(index)"
            >
              <div class="queue-main">
                <div class="file-icon">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                    <path d="M14 2H7a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7z"></path>
                    <path d="M14 2v5h5"></path>
                    <path d="M9 12h6"></path>
                    <path d="M9 16h4"></path>
                  </svg>
                </div>

                <div class="queue-copy">
                  <span class="file-name" :title="file.name">{{ file.name }}</span>
                  <p>{{ file.total }} 条链接待处理</p>
                </div>
              </div>

              <div class="queue-side">
                <div class="queue-state">
                  <span class="state-label">
                    <i class="state-dot" :class="`state-${file.status}`"></i>
                    {{ statusToText(file.status) }}
                  </span>
                  <span>{{ file.progress }} / {{ file.total }}</span>
                </div>
                <div class="mini-progress">
                  <span :style="{ width: `${file.total ? Math.round((file.progress / file.total) * 100) : 0}%` }"></span>
                </div>
              </div>
            </button>
          </div>

          <div v-else class="queue-empty">
            <div class="queue-empty-icon">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                <rect x="3" y="5" width="18" height="14" rx="3"></rect>
                <path d="M7 9h10"></path>
                <path d="M7 13h6"></path>
              </svg>
            </div>
            <h3>队列等待载入</h3>
            <p>选择 ZIP 后会在这里展示全部 TXT 文件、状态和进度。</p>
          </div>

          <div class="queue-footer">
            <div class="footer-copy">
              <span class="stat-label">结果摘要</span>
              <strong>{{ successfulLinks }} 成功 / {{ failedLinks }} 失败</strong>
              <p>{{ statusMessage }}</p>
            </div>
            <div class="footer-chip" :class="`chip-${stageMeta.tone}`">
              {{ outputDirName || "尚未选择导出目录" }}
            </div>
          </div>
        </section>
      </div>
  </main>
</template>

<style scoped>
:global(body) {
  margin: 0;
  min-width: 320px;
  min-height: 100vh;
  overflow: hidden;
  background: transparent;
}

:global(*) {
  box-sizing: border-box;
}

.app-window {
  position: relative;
  display: flex;
  flex-direction: column;
  gap: 14px;
  width: 100vw;
  height: 100vh;
  padding: 14px;
  border: 1px solid rgba(255, 255, 255, 0.84);
  /* border-radius: 28px; */
  background:
    linear-gradient(180deg, rgba(255, 255, 255, 0.8), rgba(244, 248, 255, 0.8)),
    rgba(255, 255, 255, 0.82);
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.88),
    0 28px 80px rgba(112, 139, 187, 0.22);
  backdrop-filter: blur(22px);
  -webkit-backdrop-filter: blur(22px);
  overflow: hidden;
}

.ambient {
  position: absolute;
  border-radius: 999px;
  filter: blur(14px);
  opacity: 0.82;
  pointer-events: none;
  z-index: 0;
}

.ambient-left {
  top: -110px;
  left: -70px;
  width: 300px;
  height: 300px;
  background: radial-gradient(circle, rgba(84, 165, 255, 0.28), transparent 70%);
}

.ambient-right {
  right: -96px;
  bottom: -110px;
  width: 340px;
  height: 340px;
  background: radial-gradient(circle, rgba(148, 178, 255, 0.24), transparent 68%);
}

.window-controls {
  display: flex;
  gap: 8px;
  align-items: center;
}

.window-control {
  position: relative;
  width: 30px;
  height: 30px;
  border: 1px solid rgba(164, 189, 228, 0.34);
  border-radius: 11px;
  background: rgba(255, 255, 255, 0.64);
  color: #173055;
  cursor: pointer;
  transition:
    transform 180ms ease,
    box-shadow 180ms ease,
    background-color 180ms ease,
    border-color 180ms ease;
}

.window-control:hover {
  transform: translateY(-1px);
  box-shadow: 0 10px 20px rgba(137, 159, 198, 0.16);
}

.window-control--danger:hover {
  background: rgba(235, 99, 86, 0.12);
  border-color: rgba(227, 109, 99, 0.28);
  color: #cf5d53;
}

.window-control__line,
.window-control__square,
.window-control__restore,
.window-control__close,
.window-control__close::before,
.window-control__close::after,
.window-control__restore::before,
.window-control__restore::after {
  position: absolute;
  inset: 0;
  margin: auto;
  display: block;
  content: "";
}

.window-control__line {
  width: 10px;
  height: 1.5px;
  background: currentColor;
}

.window-control__square {
  width: 10px;
  height: 8px;
  border: 1.5px solid currentColor;
  border-radius: 2px;
}

.window-control__restore::before,
.window-control__restore::after {
  width: 9px;
  height: 7px;
  border: 1.5px solid currentColor;
  border-radius: 2px;
  background: transparent;
}

.window-control__restore::before {
  transform: translate(2px, -2px);
}

.window-control__restore::after {
  transform: translate(-2px, 2px);
  background: rgba(255, 255, 255, 0.64);
}

.window-control__close {
  width: 12px;
  height: 12px;
}

.window-control__close::before,
.window-control__close::after {
  width: 12px;
  height: 1.5px;
  background: currentColor;
}

.window-control__close::before {
  transform: rotate(45deg);
}

.window-control__close::after {
  transform: rotate(-45deg);
}

.toolbar {
  position: relative;
  z-index: 1;
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  gap: 14px;
  align-items: center;
  min-height: 42px;
}

.traffic-lights img {
  width: 40px;
  height: 40px;
  border-radius: 10px;
}

.toolbar-pill,
.toolbar-button,
.badge,
.footer-chip {
  border: 1px solid rgba(164, 189, 228, 0.34);
  border-radius: 999px;
  background: rgba(255, 255, 255, 0.64);
}

.toolbar-pill {
  min-width: 0;
  padding: 10px 16px;
  color: rgba(22, 35, 59, 0.72);
  font-size: 13px;
  text-align: center;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.toolbar-button {
  padding: 10px 16px;
  color: #173055;
  font-size: 12px;
  font-weight: 700;
  letter-spacing: 0.02em;
  cursor: pointer;
  transition:
    transform 180ms ease,
    box-shadow 180ms ease,
    border-color 180ms ease;
}

.toolbar-button:hover:enabled {
  transform: translateY(-1px);
  box-shadow: 0 12px 24px rgba(137, 159, 198, 0.18);
}

.toolbar-button:disabled {
  cursor: not-allowed;
  opacity: 0.56;
}

.toolbar-button.primary {
  border-color: transparent;
  background: linear-gradient(145deg, #6eaafc, #3678ff);
  color: #fff;
  box-shadow: 0 14px 28px rgba(61, 126, 255, 0.28);
}

.panel-export-button {
  min-width: 112px;
  justify-self: end;
}

.workspace {
  position: relative;
  z-index: 1;
  display: flex;
  grid-template-columns: minmax(0, 1.12fr) minmax(360px, 0.92fr);
  gap: 18px;
  min-height: 0;
  flex: 1;
}

.panel {
  display: flex;
  flex-direction: column;
  min-height: 0;
  border: 1px solid rgba(255, 255, 255, 0.76);
  border-radius: 28px;
  background:
    linear-gradient(180deg, rgba(255, 255, 255, 0.78), rgba(244, 248, 255, 0.56)),
    rgba(255, 255, 255, 0.3);
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.88),
    0 24px 48px rgba(120, 146, 189, 0.14);
  overflow: hidden;
}

.panel-head {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  align-items: center;
  padding: 22px 22px 0;
}

.panel-head h1 {
  margin: 4px 0 0;
  font-size: clamp(24px, 2vw, 30px);
  letter-spacing: -0.05em;
}

.eyebrow,
.stat-label,
.queue-state,
.status-strip-copy,
.drop-copy p,
.stat-card p,
.insight-card p,
.queue-copy p,
.queue-empty p,
.footer-copy p,
.notice-banner p {
  color: rgba(31, 47, 76, 0.66);
}

.eyebrow,
.stat-label {
  margin: 0;
  font-size: 12px;
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.badge {
  padding: 8px 13px;
  font-size: 12px;
  color: rgba(31, 47, 76, 0.72);
}

.badge-info {
  color: #2963d1;
}

.badge-success {
  color: #1b8e52;
}

.badge-warn {
  color: #cb6458;
}

.stage-panel {
  padding-bottom: 20px;
  flex: 55%;
}

.drop-card {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 16px;
  align-items: center;
  margin: 18px 20px 0;
  padding: 16px;
  border: 1px solid rgba(145, 180, 230, 0.42);
  border-radius: 24px;
  background: linear-gradient(145deg, rgba(255, 255, 255, 0.94), rgba(244, 249, 255, 0.76));
  cursor: pointer;
  transition:
    transform 180ms ease,
    box-shadow 180ms ease,
    border-color 180ms ease;
  text-align: left;
}

.drop-card:hover:enabled {
  transform: translateY(-2px);
  border-color: rgba(92, 142, 255, 0.44);
  box-shadow: 0 18px 32px rgba(104, 157, 255, 0.14);
}

.drop-card:disabled {
  cursor: not-allowed;
  opacity: 0.72;
}

.drop-icon,
.file-icon,
.queue-empty-icon,
.notice-mark {
  display: grid;
  place-items: center;
  border-radius: 20px;
  background: linear-gradient(180deg, rgba(255, 255, 255, 0.96), rgba(232, 241, 255, 0.9));
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.92);
}

.drop-icon {
  width: 62px;
  height: 62px;
  color: #3678ff;
}

.drop-copy h2,
.insight-card h3,
.footer-copy strong,
.queue-empty h3 {
  margin: 0;
  letter-spacing: -0.04em;
}

.drop-copy h2 {
  font-size: 21px;
}

.drop-copy p,
.stat-card p,
.insight-card p,
.queue-copy p,
.queue-empty p,
.footer-copy p,
.notice-banner p,
.status-strip-copy {
  margin: 8px 0 0;
  font-size: 12px;
  line-height: 1.6;
}

.stats-grid,
.insight-grid {
  display: grid;
  gap: 14px;
  margin: 14px 20px 0;
}

.stats-grid {
  grid-template-columns: repeat(3, minmax(0, 1fr));
}

.insight-grid {
  grid-template-columns: minmax(0, 1fr) minmax(0, 0.94fr);
}

.stat-card,
.insight-card,
.queue-summary,
.queue-item,
.queue-footer {
  border: 1px solid rgba(138, 166, 214, 0.26);
  border-radius: 22px;
  background: rgba(249, 252, 255, 0.78);
}

.stat-card,
.insight-card {
  padding: 16px;
}

.stat-card strong {
  display: block;
  margin-top: 10px;
  font-size: 20px;
  letter-spacing: -0.06em;
}

.insight-card h3 {
  margin-top: 8px;
  font-size: 14px;
}

.focus-card {
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  gap: 14px;
}

.mini-progress,
.queue-progress {
  overflow: hidden;
  height: 8px;
  border-radius: 999px;
  background: rgba(205, 219, 239, 0.56);
}

.mini-progress span,
.queue-progress span {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: linear-gradient(90deg, #99d2ff, #357bff);
}

.mini-progress.is-empty span {
  width: 0;
}

.notice-banner {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 14px;
  align-items: start;
  margin: 14px 20px 0;
  padding: 16px;
  border: 1px solid rgba(255, 176, 84, 0.34);
  border-radius: 22px;
  background: rgba(255, 244, 226, 0.74);
  color: #ab6200;
}

.notice-mark {
  width: 34px;
  height: 34px;
  border-radius: 14px;
  background: linear-gradient(180deg, rgba(255, 255, 255, 0.94), rgba(255, 233, 199, 0.92));
  color: #d07800;
  font-weight: 800;
}

.notice-banner strong {
  font-size: 14px;
}

.status-strip {
  margin: 14px 20px 0;
  padding: 0 4px;
}

.status-strip-title {
  display: block;
  font-size: 14px;
  font-weight: 700;
}

.queue-panel {
  min-height: 0;
  flex: 45%;
}

.queue-summary {
  margin: 18px 20px 0;
  padding: 16px;

}
.queue-summary .queue-progress{
  margin-top: 4px;
}
.queue-summary-head,
.queue-state {
  display: flex;
  justify-content: space-between;
  gap: 10px;
  align-items: center;
}

.queue-summary-head strong {
  font-size: 22px;
  letter-spacing: -0.04em;
}

.queue-meta {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 12px;
  margin-top: 14px;
}

.queue-meta article {
  padding: 12px 14px;
  border-radius: 18px;
  background: rgba(255, 255, 255, 0.68);
}

.queue-meta span {
  display: block;
  color: rgba(31, 47, 76, 0.62);
  font-size: 12px;
}

.queue-meta strong {
  display: block;
  margin-top: 8px;
  font-size: 22px;
  letter-spacing: -0.05em;
}

.queue-list {
  display: grid;
  gap: 12px;
  margin: 14px 20px 0;
  padding-right: 6px;
  min-height: 0;
  overflow: auto;
  scrollbar-width: thin;
  scrollbar-color: rgba(142, 162, 198, 0.6) transparent;
}

.queue-list::-webkit-scrollbar {
  width: 6px;
}

.queue-list::-webkit-scrollbar-thumb {
  border-radius: 999px;
  background: rgba(142, 162, 198, 0.56);
}

.queue-item {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(170px, 0.96fr);
  gap: 14px;
  align-items: center;
  padding: 16px;
  cursor: pointer;
  text-align: left;
  transition:
    transform 180ms ease,
    border-color 180ms ease,
    box-shadow 180ms ease;
}

.queue-item:hover {
  transform: translateY(-1px);
}

.queue-item.is-selected {
  border-color: rgba(100, 157, 255, 0.46);
  box-shadow: 0 18px 32px rgba(104, 157, 255, 0.14);
}

.queue-item.is-done {
  border-color: rgba(90, 199, 133, 0.28);
}

.queue-item.is-error {
  border-color: rgba(227, 109, 99, 0.34);
}

.queue-main {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
}

.file-icon,
.queue-empty-icon {
  width: 42px;
  height: 42px;
  color: rgba(54, 102, 187, 0.8);
}

.queue-copy {
  min-width: 0;
}

.file-name {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 14px;
  font-weight: 700;
}

.queue-side {
  display: grid;
  gap: 8px;
}

.queue-state {
  font-size: 12px;
}

.state-label {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.state-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: #8ea2c6;
}

.state-pending {
  background: #8ea2c6;
}

.state-exporting {
  background: #3d7eff;
  box-shadow: 0 0 0 0 rgba(61, 126, 255, 0.38);
  animation: pulse 1.6s infinite;
}

.state-done {
  background: #2fb86b;
}

.state-error {
  background: #e36d63;
}

.queue-empty {
  display: grid;
  justify-items: center;
  gap: 10px;
  margin: 18px 20px 0;
  padding: 34px 20px;
  border: 1px dashed rgba(145, 180, 230, 0.42);
  border-radius: 24px;
  background: rgba(249, 252, 255, 0.5);
  text-align: center;
}

.queue-footer {
  display: flex;
  justify-content: space-between;
  gap: 12px;
  align-items: center;
  margin: auto 20px 16px;
  padding: 16px;
}

.footer-copy {
  min-width: 0;
}

.footer-copy strong {
  display: block;
  margin-top: 8px;
  font-size: 18px;
}

.footer-chip {
  max-width: 220px;
  padding: 10px 14px;
  font-size: 12px;
  color: rgba(31, 47, 76, 0.72);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.chip-info {
  color: #2963d1;
}

.chip-success {
  color: #1b8e52;
}

.chip-warn {
  color: #cb6458;
}

@keyframes pulse {
  0% {
    box-shadow: 0 0 0 0 rgba(61, 126, 255, 0.38);
  }
  70% {
    box-shadow: 0 0 0 8px rgba(61, 126, 255, 0);
  }
  100% {
    box-shadow: 0 0 0 0 rgba(61, 126, 255, 0);
  }
}

@media (max-width: 1120px) {
  .app-window {
    width: calc(100vw - 10px);
    height: calc(100vh - 10px);
    margin: 5px;
    min-height: calc(100vh - 10px);
    padding: 16px;
  }

  .workspace {
    grid-template-columns: 1fr;
  }

  .queue-list {
    max-height: 420px;
  }
}

@media (max-width: 820px) {
  .toolbar {
    grid-template-columns: 1fr;
  }

  .traffic-lights {
    justify-content: flex-start;
    padding: 0;
  }

  .stats-grid,
  .insight-grid,
  .queue-meta,
  .queue-item,
  .queue-footer {
    grid-template-columns: 1fr;
  }

  .drop-card {
    grid-template-columns: 1fr;
  }

  .queue-footer {
    justify-content: stretch;
    align-items: stretch;
  }

  .footer-chip {
    max-width: none;
    text-align: center;
  }
}
</style>
