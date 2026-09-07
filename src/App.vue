<script setup lang="ts">
import { onMounted, onUnmounted } from 'vue';
import { useAppStore, native } from './store';
import Icon from './components/Icon.vue';
import DevicesView from './views/DevicesView.vue';
import TasksView from './views/TasksView.vue';
import EditorView from './views/EditorView.vue';
import AssetsView from './views/AssetsView.vue';
import RunsView from './views/RunsView.vue';
import SettingsView from './views/SettingsView.vue';
const app = useAppStore();
const navigation = [
  { id: 'devices', label: '设备工作台', icon: 'screen', en: 'Devices' },
  { id: 'tasks', label: '任务库', icon: 'grid', en: 'Library' },
  { id: 'editor', label: '流程编辑器', icon: 'branch', en: 'Workflow' },
  { id: 'assets', label: '素材库', icon: 'image', en: 'Assets' },
  { id: 'runs', label: '运行记录', icon: 'clock', en: 'History' },
  { id: 'settings', label: '设置', icon: 'settings', en: 'Settings' },
];
onMounted(app.init);
onUnmounted(app.dispose);
</script>
<template>
  <div class="app-shell">
    <aside class="sidebar">
      <div class="brand">
        <span class="brand-mark"><Icon name="bolt" :size="26" /></span
        ><span>Auto Robot<small>LOCAL AUTOMATION</small></span>
      </div>
      <div class="workspace-switch">
        <span class="workspace-avatar">A</span><span>我的自动化空间<small>本地工作空间</small></span
        ><Icon name="chevron" :size="15" />
      </div>
      <div class="nav-label">工作空间</div>
      <nav>
        <button
          v-for="item in navigation"
          :key="item.id"
          :class="['nav-item', { active: app.page === item.id }]"
          @click="app.page = item.id"
        >
          <Icon :name="item.icon" /><span>{{ item.label }}</span
          ><span class="nav-count" v-if="item.id === 'devices'">{{ app.connected.length }}</span>
        </button>
      </nav>
      <div class="sidebar-bottom">
        <div class="local-badge"><span class="status-dot good" />本地运行 · 数据留在本机</div>
        <div class="sidebar-version">Auto Robot <span>v0.1.0</span></div>
      </div>
    </aside>
    <main class="main-shell">
      <header class="topbar">
        <div class="breadcrumb">
          工作空间 <Icon name="chevron" :size="13" /><strong>{{
            navigation.find((x) => x.id === app.page)?.label
          }}</strong>
        </div>
        <div class="topbar-right">
          <span class="connection-pill"
            ><span class="status-dot" :class="app.connected.length ? 'good' : 'muted'" />{{
              app.connected.length
            }}
            台设备在线</span
          ><el-button
            v-if="app.running.length"
            size="small"
            type="danger"
            plain
            @click="app.stopAll"
            ><Icon name="stop" :size="14" />停止全部 ({{ app.running.length }})</el-button
          ><span class="topbar-avatar">本地</span>
        </div>
      </header>
      <div v-if="!native" class="environment-banner">
        <Icon name="info" :size="17" />浏览器预览 ·
        可编辑任务草稿；设备连接、识别与本地存储请在桌面应用中使用。
      </div>
      <div v-if="app.connectionError" class="error-banner">
        <Icon name="info" :size="17" /><span>{{ app.connectionError }}</span
        ><el-button link @click="app.refreshDevices">重试</el-button>
      </div>
      <div
        class="page-content"
        :class="{ 'editor-page-content': app.page === 'editor' }"
        v-loading="app.loading"
      >
        <DevicesView v-if="app.page === 'devices'" /><TasksView
          v-else-if="app.page === 'tasks'"
        /><EditorView v-else-if="app.page === 'editor'" /><AssetsView
          v-else-if="app.page === 'assets'"
        /><RunsView v-else-if="app.page === 'runs'" /><SettingsView v-else />
      </div>
      <footer class="statusbar">
        <span
          ><span class="status-dot" :class="app.visionReady ? 'good' : 'muted'" />视觉引擎{{
            app.visionReady ? '就绪' : '未就绪'
          }}</span
        ><span
          >{{ app.running.length ? `${app.running.length} 个任务进行中` : '暂无运行任务' }}
          <span class="status-separator">|</span> Windows · 离线工作</span
        >
      </footer>
    </main>
  </div>
</template>
