<script setup lang="ts">
import { ref, computed } from "vue";
import { open } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import { readFile, mkdir } from "@tauri-apps/plugin-fs";
import QRCode from "qrcode";
import JSZip from "jszip";
import iconUrl from "./assets/icon.png";

type FileStatus = 'pending' | 'exporting' | 'done' | 'error';

interface TxtFile {
  name: string;
  urls: string[];
  status: FileStatus;
  progress: number;
  total: number;
}

const isExporting = ref(false);
const statusMessage = ref("");
const zipPath = ref("");
const txtFiles = ref<TxtFile[]>([]);
const exportingTxtIndex = ref(-1); // track which file is currently exporting for UI glow

const zipFileName = computed(() => {
  if (!zipPath.value) return "";
  const sep = zipPath.value.includes("\\") ? "\\" : "/";
  return zipPath.value.split(sep).pop();
});

let cachedIcon: HTMLImageElement | null = null;
const loadIcon = (): Promise<HTMLImageElement> => {
  return new Promise((resolve, reject) => {
    if (cachedIcon) return resolve(cachedIcon);
    const img = new Image();
    img.onload = () => {
      cachedIcon = img;
      resolve(img);
    };
    img.onerror = reject;
    img.src = iconUrl;
  });
};

const generateQRBuffer = async (text: string): Promise<Uint8Array> => {
  const canvasWidth = 2953;
  const canvasHeight = 2953;
  
  const paddingY = Math.round(canvasHeight * 0.14); 
  const qrSize = canvasHeight - paddingY * 2;
  const paddingX = Math.round((canvasWidth - qrSize) / 2);

  const canvas = document.createElement("canvas");
  canvas.width = canvasWidth;
  canvas.height = canvasHeight;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Could not get 2d context");

  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, canvasWidth, canvasHeight);

  const qrCanvas = document.createElement("canvas");
  await QRCode.toCanvas(qrCanvas, text, {
    width: qrSize,
    margin: 0,
    errorCorrectionLevel: "M", 
  });

  ctx.drawImage(qrCanvas, paddingX, paddingY);

  try {
    const icon = await loadIcon();
    const iconSize = Math.round(qrSize * 0.2);
    const iconX = (canvasWidth - iconSize) / 2;
    const iconY = (canvasHeight - iconSize) / 2;
    ctx.drawImage(icon, iconX, iconY, iconSize, iconSize);
  } catch (err) {
    console.error("Failed to load icon for QR code", err);
  }

  const dataUrl = canvas.toDataURL("image/png");
  const base64 = dataUrl.split(",")[1];
  const binaryString = window.atob(base64);
  const len = binaryString.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = binaryString.charCodeAt(i);
  }
  return bytes;
};

const handleSelectZip = async () => {
   const selectedPath = await open({
      multiple: false,
      filters: [{
         name: "Zip files",
         extensions: ["zip"]
      }]
   });

   if (!selectedPath || typeof selectedPath !== "string") return;
   
   zipPath.value = selectedPath;
   statusMessage.value = "正在读取 ZIP 文件...";
   txtFiles.value = [];
   
   try {
       const fileData = await readFile(selectedPath);
       const zip = await JSZip.loadAsync(fileData, {
           decodeFileName: function (bytes) {
               // 适配 Windows 下压缩产生的默认 GBK 中文编码，防止文件名显示乱码
               return new TextDecoder('gbk').decode(new Uint8Array(bytes as any));
           }
       });
       
       const parsedTxtFiles: TxtFile[] = [];
       for (const [filename, fileInfo] of Object.entries(zip.files)) {
           if (!fileInfo.dir && filename.toLowerCase().endsWith(".txt")) {
               const content = await fileInfo.async("string");
               const urls = content.split(/\r?\n/).map(u => u.trim()).filter(Boolean);
               if (urls.length > 0) {
                   parsedTxtFiles.push({
                       name: filename.split("/").pop() || filename,
                       urls: urls,
                       status: 'pending',
                       progress: 0,
                       total: urls.length
                   });
               }
           }
       }
       
       if (parsedTxtFiles.length === 0) {
           statusMessage.value = "ZIP 压缩包中未找到任何包含链接的文本文件。";
       } else {
           parsedTxtFiles.sort((a, b) => a.name.localeCompare(b.name));
           txtFiles.value = parsedTxtFiles;
           statusMessage.value = `解析成功，找到 ${parsedTxtFiles.length} 个文件。`;
       }
   } catch(e) {
       console.error(e);
       statusMessage.value = "解析 ZIP 文件失败。";
   }
};

const handleExport = async () => {
    if (txtFiles.value.length === 0) return;
    
    const selectedPath = await open({
      directory: true,
      multiple: false,
      title: "Select Export Folder",
    });

    if (!selectedPath || typeof selectedPath !== "string") {
      statusMessage.value = "导出已取消。";
      return;
    }
    
    isExporting.value = true;
    statusMessage.value = "正在导出中...";
    
    const isWindows = typeof selectedPath === "string" && selectedPath.includes("\\");
    const sep = isWindows ? "\\" : "/";
    let exportCount = 0;

    for (let fileIndex = 0; fileIndex < txtFiles.value.length; fileIndex++) {
        const txtFile = txtFiles.value[fileIndex];
        exportingTxtIndex.value = fileIndex;
        
        txtFile.status = 'exporting';
        txtFile.progress = 0;
        
        const baseTxtName = txtFile.name.replace(/\.[^/.]+$/, "");
        
        // Ensure path ends with separator before adding folder name
        const basePath = selectedPath.endsWith(sep) ? selectedPath : selectedPath + sep;
        const dirPath = `${basePath}${baseTxtName}`;
        
        // Try creating the directory
        try {
            await mkdir(dirPath, { recursive: true });
        } catch (dirErr) {
            console.warn("Directory might already exist:", dirErr);
        }
        
        for (let i = 0; i < txtFile.urls.length; i++) {
            const urlStr = txtFile.urls[i];
            const fileName = `${baseTxtName}_${i + 1}.png`; 
            const filePath = `${dirPath}${sep}${fileName}`;
            
            try {
                const buffer = await generateQRBuffer(urlStr);
                await invoke("save_file", {
                  path: filePath,
                  contents: Array.from(buffer),
                });
            } catch(e) {
                console.error(`Failed to export ${fileName}`, e);
            }
            
            txtFile.progress = i + 1;
            exportCount++;
            
            if ((i + 1) % 4 === 0) {
              await new Promise((resolve) => setTimeout(resolve, 10)); // tiny sleep for UI updates
            }
        }
        
        txtFile.status = 'done';
    }
    
    exportingTxtIndex.value = -1;
    isExporting.value = false;
    statusMessage.value = `导出完成！共生成 ${exportCount} 张二维码。`;
};

const statusToText = (status: FileStatus) => {
    switch (status) {
        case 'pending': return '等待中';
        case 'exporting': return '正在导出';
        case 'done': return '已完成';
        case 'error': return '错误';
        default: return '';
    }
};
</script>

<template>
  <main class="container">
    <div class="glass-container">
      <div class="header">
        <div class="header-left">
          <div class="app-icon">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
               <rect x="3" y="3" width="18" height="18" rx="4" ry="4"></rect>
               <rect x="7" y="7" width="3" height="3"></rect>
               <rect x="14" y="7" width="3" height="3"></rect>
               <rect x="7" y="14" width="3" height="3"></rect>
               <path d="M14 14h3v3h-3z"></path>
            </svg>
          </div>
          <h2 class="title">导出工具</h2>
        </div>
        
        <button
          @click="handleExport"
          :disabled="isExporting || txtFiles.length === 0"
          class="export-btn top-btn"
          v-if="txtFiles.length > 0"
        >
          {{ isExporting ? "正在导出..." : "全部导出" }}
        </button>
      </div>

      <div class="controls drop-zone" @click="handleSelectZip" :class="{ 'disabled': isExporting }">
        <svg class="upload-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <polyline points="16 16 12 12 8 16"></polyline>
          <line x1="12" y1="12" x2="12" y2="21"></line>
          <path d="M20.39 18.39A5 5 0 0 0 18 9h-1.26A8 8 0 1 0 3 16.3"></path>
        </svg>
        <div class="drop-text">
          <span class="primary-text">{{ zipFileName ? zipFileName : '选择 ZIP 压缩文件' }}</span>
          <span class="secondary-text" v-if="!zipFileName">支持处理多个文本或批量资源包</span>
        </div>
      </div>

      <!-- TXT List -->
      <div class="scroll-area" v-if="txtFiles.length > 0">
        <div class="txt-list">
          <div 
            v-for="(file, index) in txtFiles" 
            :key="index" 
            class="txt-item"
            :class="{ 'is-active': index === exportingTxtIndex }"
          >
            <div class="txt-info">
              <div class="txt-icon">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path>
                  <polyline points="14 2 14 8 20 8"></polyline>
                  <line x1="16" y1="13" x2="8" y2="13"></line>
                  <line x1="16" y1="17" x2="8" y2="17"></line>
                  <polyline points="10 9 9 9 8 9"></polyline>
                </svg>
              </div>
              <div class="txt-details">
                <span class="txt-name" :title="file.name">{{ file.name }}</span>
                <span class="txt-meta">{{ file.total }} 条链接</span>
              </div>
            </div>

            <div class="progress-section">
              <div class="status-indicator">
                <span class="status-dot" :class="file.status"></span>
                <span class="status-label">{{ statusToText(file.status) }}</span>
                <span class="progress-percent" v-if="file.status !== 'pending'">
                  {{ file.total > 0 ? Math.round((file.progress / file.total) * 100) : 0 }}%
                </span>
              </div>
              <div class="progress-track" v-if="file.status !== 'pending'">
                <div
                  class="progress-fill"
                  :class="{ 'fill-done': file.status === 'done' }"
                  :style="{ width: file.total > 0 ? (file.progress / file.total) * 100 + '%' : '0%' }"
                ></div>
              </div>
            </div>
          </div>
        </div>
      </div>

      <div class="footer" v-if="statusMessage">
        <p class="status-message" :class="{ 'visible': statusMessage, 'success': statusMessage.includes('完成') || statusMessage.includes('成功') }">
          {{ statusMessage }}
        </p>
      </div>
    </div>
  </main>
</template>

<style scoped>
:root {
  --cupertino-blue: #0A84FF;
  --cupertino-blue-hover: #0070E0;
  --cupertino-green: #34C759;
  --cupertino-grey: #8E8E93;
  --bg-color: #F2F2F7;
  --surface-color: rgba(255, 255, 255, 0.7);
  --text-primary: #1C1C1E;
  --text-secondary: #8E8E93;
  --border-color: rgba(60, 60, 67, 0.1);
}

@media (prefers-color-scheme: dark) {
  :root {
    --bg-color: #000000;
    --surface-color: rgba(28, 28, 30, 0.7);
    --text-primary: #F2F2F7;
    --border-color: rgba(84, 84, 88, 0.5);
  }
}

.container {
  display: flex;
  justify-content: center;
  align-items: flex-start;
  height: 100vh;
  margin: 0;
  padding: 0; /* 取消外侧边距，更贴合桌面程序 */
  background-color: var(--bg-color);
  color: var(--text-primary);
  font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
  box-sizing: border-box;
}

.glass-container {
  width: 100%;
  height: 100%; /* 实现全高容器布局 */
  background: var(--surface-color);
  backdrop-filter: blur(20px);
  -webkit-backdrop-filter: blur(20px);
  padding: 16px; 
  display: flex;
  flex-direction: column;
  gap: 16px;
  box-sizing: border-box;
}

.header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  flex-shrink: 0;
}

.header-left {
  display: flex;
  align-items: center;
  gap: 12px;
}

.app-icon {
  width: 38px;
  height: 38px;
  background: linear-gradient(135deg, #0A84FF, #5E5CE6);
  border-radius: 10px;
  display: flex;
  justify-content: center;
  align-items: center;
  color: white;
  box-shadow: 0 4px 8px rgba(10, 132, 255, 0.3);
}

.app-icon svg {
  width: 20px;
  height: 20px;
}

.title {
  margin: 0;
  font-size: 18px;
  font-weight: 600;
  letter-spacing: -0.5px;
}

.drop-zone {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 20px 16px;
  background: rgba(10, 132, 255, 0.05);
  border: 1.5px dashed rgba(10, 132, 255, 0.3);
  border-radius: 14px;
  cursor: pointer;
  transition: all 0.3s cubic-bezier(0.25, 0.8, 0.25, 1);
  flex-shrink: 0;
}

.drop-zone:hover:not(.disabled) {
  background: rgba(10, 132, 255, 0.1);
  border-color: var(--cupertino-blue);
}

.drop-zone.disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.upload-icon {
  width: 26px;
  height: 26px;
  color: var(--cupertino-blue);
}

.drop-text {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
}

.primary-text {
  font-weight: 600;
  font-size: 14px;
  color: var(--cupertino-blue);
}

.secondary-text {
  font-size: 12px;
  color: var(--text-secondary);
}

.scroll-area {
  margin: 0;
  flex: 1; /* 内容区域自动占据伸缩剩余空间，保证内容超出时拥有自己的滚动逻辑 */
  overflow-y: auto;
  border-radius: 12px;
  padding: 2px;
  /* 取消滚动条 */
  scrollbar-width: none; /* Firefox */
  -ms-overflow-style: none;  /* Internet Explorer 10+ */
}

.scroll-area::-webkit-scrollbar {
  display: none; /* Safari and Chrome */
}

.txt-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

/* 优化每个 txt 的样式与高度 */
.txt-item {
  display: flex;
  flex-direction: column;
  gap: 8px; /* 减小间距 */
  padding: 10px 12px; /* 进一步瘦身内边距 */
  background: rgba(255,255,255,0.4);
  border: 1px solid var(--border-color);
  border-radius: 12px;
  transition: all 0.3s ease;
}

@media (prefers-color-scheme: dark) {
  .txt-item {
    background: rgba(50,50,50,0.4);
  }
}

.txt-item.is-active {
  background: rgba(10, 132, 255, 0.08);
  border-color: rgba(10, 132, 255, 0.3);
  transform: scale(1.01);
}

.txt-info {
  display: flex;
  align-items: center;
  gap: 10px;
}

.txt-icon {
  width: 30px;
  height: 30px;
  background: #E5E5EA;
  border-radius: 8px;
  display: flex;
  justify-content: center;
  align-items: center;
  color: #8E8E93;
}

@media (prefers-color-scheme: dark) {
  .txt-icon {
    background: #3A3A3C;
    color: #AEAEB2;
  }
}

.txt-icon svg {
  width: 16px;
  height: 16px;
}

.txt-details {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-width: 0;
  line-height: 1.2;
}

.txt-name {
  font-weight: 600;
  font-size: 14px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.txt-meta {
  font-size: 11px;
  color: var(--text-secondary);
  margin-top: 2px;
}

.progress-section {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.status-indicator {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11px; /* 瘦身体积 */
  font-weight: 500;
}

.status-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--text-secondary);
}

.status-dot.pending { background: var(--text-secondary); }
.status-dot.exporting { 
  background: var(--cupertino-blue); 
  animation: pulse 1.5s infinite;
}
.status-dot.done { background: var(--cupertino-green); }
.status-dot.error { background: #FF3B30; }

@keyframes pulse {
  0% { box-shadow: 0 0 0 0 rgba(10, 132, 255, 0.4); }
  70% { box-shadow: 0 0 0 6px rgba(10, 132, 255, 0); }
  100% { box-shadow: 0 0 0 0 rgba(10, 132, 255, 0); }
}

.status-label {
  color: var(--text-secondary);
  flex: 1;
}

.progress-percent {
  color: var(--text-primary);
  font-variant-numeric: tabular-nums;
  font-size: 11px;
}

.progress-track {
  width: 100%;
  height: 4px; /* 更为轻薄的进度条 */
  background: var(--border-color);
  border-radius: 2px;
  overflow: hidden;
  position: relative;
}

.progress-fill {
  height: 100%;
  background: var(--cupertino-blue);
  border-radius: 2px;
  transition: width 0.1s linear;
}

.progress-fill.fill-done {
  background: var(--cupertino-green);
}

.footer {
  display: flex;
  flex-direction: column;
  align-items: center;
  flex-shrink: 0;
}

/* 导出按钮作为核心行为移至顶部 */
.export-btn {
  padding: 8px 16px;
  background: var(--cupertino-blue);
  color: white; /* 确保文字是白色 */
  border: none;
  border-radius: 20px; /* 圆角按钮风格 */
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  transition: all 0.2s ease;
  box-shadow: 0 2px 8px rgba(10, 132, 255, 0.2);
}

.export-btn:hover:not(:disabled) {
  background: var(--cupertino-blue-hover);
  transform: translateY(-1px);
}

.export-btn:active:not(:disabled) {
  transform: translateY(1px);
  box-shadow: 0 1px 4px rgba(10, 132, 255, 0.2);
}

.export-btn:disabled {
  background: var(--border-color);
  color: #a1a1aa; /* 更加明显的灰色 */
  box-shadow: none;
  cursor: not-allowed;
  opacity: 0.8;
}

.status-message {
  margin: 0;
  font-size: 12px;
  color: var(--text-secondary);
  opacity: 0;
  transition: opacity 0.3s ease;
  text-align: center;
}

.status-message.visible {
  opacity: 1;
}

.status-message.success {
  color: var(--cupertino-green);
}
</style>

<style>
body {
  margin: 0;
  padding: 0;
  background-color: transparent;
  overflow: hidden; /* 防止系统外层的滚动条 */
}
</style>
