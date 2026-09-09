<script setup lang="ts">
import { computed, ref } from 'vue';
import { useAppStore, ipc, attempt } from '../store';
import { statusNames } from '../types';
import type { DeviceInfo, DeviceProfile } from '../types';
import Icon from '../components/Icon.vue';
import ScreenInspector from '../components/ScreenInspector.vue';
import RunLauncher from '../components/RunLauncher.vue';
const app = useAppStore();
const connecting = ref(false),
  address = ref(''),
  pairingAddress = ref(''),
  code = ref(''),
  busy = ref(false),
  connectionTab = ref('connect'),
  taskId = ref('');
const selected = computed(() => app.devices.find((d) => d.serial === app.selectedSerial));
const queue = computed(() => app.running.filter((r) => r.deviceSerial === app.selectedSerial));
const selectedTask = computed(() => app.tasks.find((t) => t.id === taskId.value));
const reconnecting = ref('');
const knownDevices = computed(() => [
  ...app.devices,
  ...app.profiles
    .filter((p) => !app.devices.some((d) => d.serial === p.serial))
    .map((p) => ({ serial: p.serial, model: p.name, state: 'offline' }) as DeviceInfo),
]);
async function connectAddress(value: string) {
  const target = value.trim();
  await ipc('connect_device', { address: target });
  const devices = await ipc<DeviceInfo[]>('list_devices');
  const device = devices.find((d) => d.serial === target && d.state === 'device');
  if (!device)
    throw new Error(
      '设备尚未连接成功，请检查连接地址、设备网络及调试授权。无线调试端口变化时需重新填写连接地址。',
    );
  if (!app.profiles.some((p) => p.serial === target)) {
    const profile: DeviceProfile = {
      schemaVersion: 1,
      serial: target,
      name: device.model || target,
    };
    await ipc('save_profile', { profile });
    if (!app.profiles.some((p) => p.serial === target)) app.profiles.push(profile);
  }
  app.devices = devices;
  app.selectedSerial = target;
}
async function reconnect(device: DeviceInfo) {
  if (reconnecting.value || busy.value) return;
  if (!device.serial.includes(':')) {
    connectionTab.value = 'usb';
    connecting.value = true;
    await app.refreshDevices();
    return;
  }
  reconnecting.value = device.serial;
  try {
    await attempt(() => connectAddress(device.serial), '设备已连接');
  } finally {
    reconnecting.value = '';
  }
}
async function connect() {
  busy.value = true;
  await attempt(
    async () => {
      if (connectionTab.value === 'pair')
        await ipc('pair_device', { address: pairingAddress.value, code: code.value });
      else await connectAddress(address.value);
      await app.refreshDevices();
      if (connectionTab.value === 'connect') connecting.value = false;
    },
    connectionTab.value === 'pair' ? '配对完成，请使用连接端口连接' : '设备已连接并保存',
  );
  busy.value = false;
}
async function disconnect() {
  if (!selected.value) return;
  await attempt(async () => {
    await ipc('disconnect_device', { serial: selected.value!.serial });
    await app.refreshDevices();
  });
}
async function control(runId: string, action: string) {
  await attempt(() => ipc('control_run', { runId, action }));
}
</script>
<template>
  <div class="page-heading">
    <div>
      <div class="eyebrow">DEVICE WORKSPACE</div>
      <h1>设备工作台</h1>
      <p>连接你的 Android 设备，让重复操作自动完成。</p>
    </div>
    <div class="actions">
      <el-button @click="app.refreshDevices"><Icon name="refresh" :size="16" />刷新设备</el-button
      ><el-button type="primary" @click="connecting = true"
        ><Icon name="plus" :size="17" />连接设备</el-button
      >
    </div>
  </div>
  <div class="stats-grid">
    <div class="stat-card">
      <div class="stat-icon blue"><Icon name="phone" /></div>
      <div>
        <span>在线设备</span><strong>{{ app.connected.length }}<small>台</small></strong>
      </div>
      <span class="stat-foot">USB / 无线 / 模拟器</span>
    </div>
    <div class="stat-card">
      <div class="stat-icon green"><Icon name="play" /></div>
      <div>
        <span>正在运行</span
        ><strong
          >{{ app.running.filter((r) => r.status === 'running').length
          }}<small>个任务</small></strong
        >
      </div>
      <span class="stat-foot">多设备独立执行</span>
    </div>
    <div class="stat-card">
      <div class="stat-icon purple"><Icon name="grid" /></div>
      <div>
        <span>可用任务</span
        ><strong
          >{{ app.tasks.filter((t) => t.category !== 'subflow').length }}<small>个</small></strong
        >
      </div>
      <button class="text-link stat-foot" @click="app.page = 'tasks'">前往任务库 →</button>
    </div>
  </div>
  <div class="device-layout">
    <section class="panel device-list">
      <div class="panel-title">
        <h3>
          我的设备 <span class="count-badge">{{ knownDevices.length }}</span>
        </h3>
        <Icon name="phone" :size="17" />
      </div>
      <div v-if="!knownDevices.length" class="empty-state device-empty">
        <div class="empty-device">
          <Icon name="phone" :size="50" /><span class="status-dot muted" />
        </div>
        <h3>连接第一台设备</h3>
        <p>通过 USB 连接并开启 USB 调试<br />或添加无线设备与模拟器。</p>
        <el-button @click="connecting = true"><Icon name="plus" :size="15" />添加设备</el-button>
      </div>
      <div
        v-for="device in knownDevices"
        :key="device.serial"
        :class="['device-card', { selected: app.selectedSerial === device.serial }]"
      >
        <button class="device-select" @click="app.selectedSerial = device.serial">
          <span class="device-symbol"><Icon name="phone" :size="27" /></span>
          <div>
            <strong>{{ app.deviceName(device.serial) }}</strong
            ><small>{{ device.serial }}</small
            ><span
              ><span class="status-dot" :class="device.state === 'device' ? 'good' : 'muted'" />{{
                statusNames[device.state] || device.state
              }}
              <template v-if="device.androidVersion"
                >· Android {{ device.androidVersion }}</template
              ></span
            >
          </div>
          <Icon name="chevron" :size="16" />
        </button>
        <el-button
          v-if="device.state !== 'device'"
          size="small"
          type="primary"
          plain
          :loading="reconnecting === device.serial"
          :disabled="!!reconnecting || busy"
          @click="reconnect(device)"
        >
          {{ device.serial.includes(':') ? '连接' : '连接指引' }}
        </el-button>
      </div>
      <div class="device-tip">
        <Icon name="info" :size="16" />
        <p>
          连接成功后自动保存。无线设备和模拟器可点击重连；USB
          设备需插入数据线并授权。无线端口变化时请重新添加连接地址。
        </p>
      </div>
    </section>
    <section class="panel screen-panel">
      <div class="panel-title">
        <h3>
          屏幕预览 <span v-if="selected" class="subtle">{{ selected.model }}</span>
        </h3>
        <div class="actions">
          <el-button
            v-if="selected?.state === 'device' && selected.serial.includes(':')"
            size="small"
            link
            type="danger"
            @click="disconnect"
            >断开</el-button
          ><span class="tiny-label">{{
            selected?.width ? `${selected.width} × ${selected.height}` : '原始分辨率坐标'
          }}</span>
        </div>
      </div>
      <ScreenInspector
        :serial="selected?.state === 'device' ? app.selectedSerial : ''"
        :interactive="true"
      />
    </section>
    <section class="panel queue-panel">
      <div class="panel-title">
        <h3>执行队列</h3>
        <span class="count-badge">{{ queue.length }}</span>
      </div>
      <div class="queue-launch">
        <label>选择任务</label
        ><el-select v-model="taskId" placeholder="选择一个任务" style="width: 100%"
          ><el-option
            v-for="task in app.tasks.filter((t) => t.category !== 'subflow')"
            :key="task.id"
            :value="task.id"
            :label="task.name" /></el-select
        ><RunLauncher v-if="selectedTask" :task="selectedTask" />
        <p>每台设备按加入顺序执行任务。</p>
      </div>
      <div v-if="!queue.length" class="empty-state compact">
        <Icon name="layers" :size="30" />
        <h4>队列是空的</h4>
        <p>添加任务，即可开始自动化。</p>
      </div>
      <div v-for="run in queue" :key="run.id" class="queue-item">
        <div class="queue-item-title">
          <span class="status-dot" :class="run.status === 'running' ? 'good' : 'muted'" /><strong>{{
            run.taskName
          }}</strong>
        </div>
        <p>{{ statusNames[run.status] }} · 已执行 {{ run.steps }} 步</p>
        <div class="actions">
          <el-button
            size="small"
            @click="control(run.id, run.status === 'paused' ? 'resume' : 'pause')"
            >{{ run.status === 'paused' ? '继续' : '暂停' }}</el-button
          ><el-button v-if="run.status === 'paused'" size="small" @click="control(run.id, 'step')"
            >单步</el-button
          ><el-button size="small" type="danger" plain @click="control(run.id, 'stop')"
            >停止</el-button
          >
        </div>
      </div>
    </section>
  </div>
  <div class="getting-started">
    <div class="getting-icon"><Icon name="bolt" :size="25" /></div>
    <div>
      <h3>从一个小任务开始</h3>
      <p>连接设备 → 截取并校准素材 → 编排流程 → 运行与调试</p>
    </div>
    <el-button text @click="app.page = 'tasks'"
      >浏览任务模板 <Icon name="arrow" :size="16"
    /></el-button>
  </div>
  <el-dialog v-model="connecting" title="连接 Android 设备" width="500"
    ><el-tabs v-model="connectionTab"
      ><el-tab-pane label="无线 / 模拟器连接" name="connect"
        ><el-alert
          title="手机需开启无线调试；模拟器使用其 ADB 地址。"
          type="info"
          :closable="false" /><el-form label-position="top"
          ><el-form-item label="连接地址（IP:端口）"
            ><el-input
              v-model="address"
              placeholder="192.168.1.100:5555" /></el-form-item></el-form></el-tab-pane
      ><el-tab-pane label="Android 无线配对" name="pair"
        ><el-form label-position="top"
          ><el-form-item label="配对地址（IP:配对端口）"
            ><el-input
              v-model="pairingAddress"
              placeholder="手机无线调试页面显示的配对地址" /></el-form-item
          ><el-form-item label="六位配对码"
            ><el-input v-model="code" maxlength="6" placeholder="123456" /></el-form-item
        ></el-form>
        <p class="helper">
          配对端口和连接端口可能不同，配对成功后切换到连接标签完成连接。
        </p></el-tab-pane
      ><el-tab-pane label="USB 连接" name="usb"
        ><div class="help-steps">
          <p><b>01</b>在手机开发者选项中开启 USB 调试。</p>
          <p><b>02</b>使用数据线连接电脑，在手机上允许调试授权。</p>
          <p><b>03</b>返回工作台点击“刷新设备”。</p>
        </div></el-tab-pane
      ></el-tabs
    ><template #footer
      ><el-button @click="connecting = false">关闭</el-button
      ><el-button v-if="connectionTab !== 'usb'" type="primary" :loading="busy" @click="connect">{{
        connectionTab === 'pair' ? '配对设备' : '连接设备'
      }}</el-button></template
    ></el-dialog
  >
</template>
