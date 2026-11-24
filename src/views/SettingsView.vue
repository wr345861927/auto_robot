<script setup lang="ts">
import { ref } from 'vue';
import { open } from '@tauri-apps/plugin-dialog';
import { ElMessageBox } from 'element-plus';
import { useAppStore, ipc, attempt, native } from '../store';
import { clone } from '../types';
import Icon from '../components/Icon.vue';
const app = useAppStore(),
  draft = ref(clone(app.settings)),
  busy = ref(false),
  visionBusy = ref(false),
  profileNames = ref<Record<string, string>>({});
app.devices.forEach((d) => (profileNames.value[d.serial] = app.deviceName(d.serial)));
async function chooseAdb() {
  await attempt(async () => {
    const path = await open({ multiple: false, filters: [{ name: 'ADB', extensions: ['exe'] }] });
    if (typeof path === 'string') draft.value.adbPath = path;
  });
}
async function save() {
  busy.value = true;
  await attempt(async () => {
    await ipc('save_settings', { settings: draft.value });
    await app.refresh();
    await app.refreshDevices();
  }, '设置已保存');
  busy.value = false;
}
async function cleanup() {
  await attempt(async () => {
    await ElMessageBox.confirm(
      `清理超过 ${app.settings.retentionDays} 天的运行记录与截图？此操作无法撤销。`,
      '清理历史',
      { type: 'warning' },
    );
    await ipc('cleanup_history');
    await app.refresh();
  }, '历史记录清理完成');
}
async function retryVision() {
  visionBusy.value = true;
  try {
    await attempt(() => app.refresh());
  } finally {
    visionBusy.value = false;
  }
}
async function saveProfile(serial: string) {
  await attempt(async () => {
    await ipc('save_profile', {
      profile: {
        ...app.profiles.find((p) => p.serial === serial),
        serial,
        name: profileNames.value[serial],
      },
    });
    await app.refresh();
  }, '设备名称已保存');
}
</script>
<template>
  <div class="page-heading">
    <div>
      <div class="eyebrow">PREFERENCES</div>
      <h1>设置</h1>
      <p>配置本机运行环境与数据保留方式。</p>
    </div>
    <el-button type="primary" :loading="busy" @click="save"
      ><Icon name="save" :size="16" />保存设置</el-button
    >
  </div>
  <div class="settings-layout">
    <div class="settings-main">
      <section class="panel settings-section">
        <div class="settings-section-title">
          <span class="stat-icon blue"><Icon name="link" /></span>
          <div>
            <h3>设备连接</h3>
            <p>使用内置 ADB，或指定已有的 Android platform-tools。</p>
          </div>
        </div>
        <el-form label-position="top"
          ><el-form-item label="ADB 可执行文件"
            ><div class="inline-form">
              <el-input
                v-model="draft.adbPath"
                placeholder="留空使用内置 ADB"
                clearable
              /><el-button @click="chooseAdb">选择文件</el-button>
            </div></el-form-item
          ><el-form-item label="预览与新任务的默认取屏方式">
            <el-radio-group v-model="draft.screenSource">
              <el-radio-button value="screenshot">截图</el-radio-button>
              <el-radio-button value="video">视频流</el-radio-button>
            </el-radio-group>
          </el-form-item>
          <el-form-item v-if="draft.screenSource === 'video'" label="视频流帧率（FPS）">
            <el-input-number v-model="draft.streamFps" :min="1" :max="60" :precision="0" />
            <span class="field-hint"
              >默认 10 FPS；实际帧率受设备和画面变化影响。帧率越高，采集负载越大。</span
            >
          </el-form-item>
          <p class="helper">
            已配置的任务使用自己的取屏策略；旧任务缺少配置时使用这里的默认值。运行中的视频任务与同设备预览共用任务帧率，结束后预览恢复本机设置。
            节点选择“ADB 重新截图”始终执行 ADB
            截图。节点取屏遇到视频流异常时自动回退；视频预览异常时提示并停止刷新。
          </p>
          <el-form-item label="预览刷新间隔（毫秒）"
            ><el-input-number
              v-model="draft.previewIntervalMs"
              :min="500"
              :max="60000"
              :step="500"
            /><span class="field-hint"
              >只影响界面预览刷新，不限制视频流采集帧率。</span
            ></el-form-item
          ></el-form
        >
      </section>
      <section class="panel settings-section">
        <div class="settings-section-title">
          <span class="stat-icon purple"><Icon name="scan" /></span>
          <div>
            <h3>本地识别引擎</h3>
            <p>OpenCV 图片匹配与 RapidOCR 离线文字识别。</p>
          </div>
        </div>
        <div class="setting-row">
          <div>
            <b>视觉引擎状态</b>
            <p>模型与识别程序随应用安装，无需云端服务。</p>
          </div>
          <div class="actions">
            <span class="run-status" :class="app.visionReady ? 'completed' : 'paused'">{{
              app.visionReady ? '已就绪' : '未就绪'
            }}</span
            ><el-button :loading="visionBusy" :disabled="!native" @click="retryVision">{{
              app.visionReady ? '重新检查' : '重试'
            }}</el-button>
          </div>
        </div>
        <el-alert
          v-if="!app.visionReady && app.visionError"
          :title="app.visionError"
          type="error"
          :closable="false"
          show-icon
          style="white-space: pre-wrap; overflow-wrap: anywhere"
        />
        <div class="setting-row">
          <div>
            <b>并行识别进程</b>
            <p>多设备共享进程池，最多两个进程。</p>
          </div>
          <el-input-number v-model="draft.visionWorkers" :min="1" :max="2" />
        </div>
      </section>
      <section class="panel settings-section">
        <div class="settings-section-title">
          <span class="stat-icon green"><Icon name="folder" /></span>
          <div>
            <h3>存储与历史</h3>
            <p>任务配置、素材和运行记录保存在本机。</p>
          </div>
        </div>
        <div class="setting-row">
          <div>
            <b>保留天数</b>
            <p>清理时删除超过保留期限的历史记录与截图。</p>
          </div>
          <el-input-number v-model="draft.retentionDays" :min="1" :max="365" />
        </div>
        <div class="setting-row">
          <div>
            <b>应用数据目录</b>
            <p class="data-directory">{{ app.dataDir || '在桌面应用中显示实际路径' }}</p>
          </div>
          <el-button @click="attempt(() => ipc('open_data_dir'))">打开目录</el-button>
        </div>
        <div class="setting-row">
          <div>
            <b>清理历史记录</b>
            <p>任务配置与素材不会被删除。</p>
          </div>
          <el-button type="danger" plain @click="cleanup">立即清理</el-button>
        </div>
      </section>
      <section v-if="app.devices.length" class="panel settings-section">
        <h3>设备显示名称</h3>
        <div v-for="device in app.devices" :key="device.serial" class="setting-row">
          <div>
            <b>{{ device.serial }}</b>
            <p>{{ device.model }}</p>
          </div>
          <div class="inline-form">
            <el-input v-model="profileNames[device.serial]" /><el-button
              @click="saveProfile(device.serial)"
              >保存</el-button
            >
          </div>
        </div>
      </section>
    </div>
    <aside>
      <div class="panel about-panel">
        <span class="about-mark"><Icon name="bolt" :size="35" /></span>
        <h2>Auto Robot</h2>
        <p>你的本地自动化工作空间</p>
        <span class="version-chip">版本 0.1.0</span>
        <div class="about-divider" />
        <div class="about-feature"><Icon name="check" :size="16" />数据始终留在本机</div>
        <div class="about-feature"><Icon name="check" :size="16" />无需后端服务器</div>
        <div class="about-feature"><Icon name="check" :size="16" />多设备独立任务队列</div>
      </div>
      <div class="hint-panel vertical">
        <Icon name="info" /><b>后台运行</b>
        <p>关闭窗口会进入系统托盘。托盘菜单提供“停止全部任务”和“退出”。明确退出后停止调度。</p>
        <p>全局停止快捷键：<kbd>Ctrl + Alt + F12</kbd></p>
      </div>
    </aside>
  </div>
</template>
