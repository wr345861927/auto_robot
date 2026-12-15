<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue';
import { ElMessageBox, type DropdownInstance } from 'element-plus';
import { useAppStore, ipc, attempt } from '../store';
import { statusNames } from '../types';
import type { DeviceInfo } from '../types';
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
const deviceMenu = ref<DropdownInstance>();
const menuAnchor = ref<{ serial: string; getBoundingClientRect: () => DOMRect }>();
const menuDevice = computed(() =>
    knownDevices.value.find((item) => item.serial === menuAnchor.value?.serial),
);
const menuDisabled = computed(() => !menuDevice.value || deviceBusy(menuDevice.value.serial));

function deviceBusy(serial: string) {
    return busy.value || !!reconnecting.value || app.running.some((run) => run.deviceSerial === serial);
}
async function openDeviceMenu(event: MouseEvent, serial: string) {
    const position = event.clientX || event.clientY
        ? new DOMRect(event.clientX, event.clientY)
        : (event.currentTarget as HTMLElement).getBoundingClientRect();
    menuAnchor.value = { serial, getBoundingClientRect: () => position };
    await nextTick();
    deviceMenu.value?.handleOpen();
}
function closeDeviceMenu() {
    deviceMenu.value?.handleClose();
}
onMounted(() => {
    window.addEventListener('contextmenu', closeDeviceMenu);
    window.addEventListener('blur', closeDeviceMenu);
    window.addEventListener('wheel', closeDeviceMenu, { passive: true });
    window.addEventListener('resize', closeDeviceMenu);
});
onUnmounted(() => {
    window.removeEventListener('contextmenu', closeDeviceMenu);
    window.removeEventListener('blur', closeDeviceMenu);
    window.removeEventListener('wheel', closeDeviceMenu);
    window.removeEventListener('resize', closeDeviceMenu);
});

function openConnection(tab: 'connect' | 'usb' = 'connect') {
    connectionTab.value = tab;
    connecting.value = true;
}
async function connectAddress(value: string) {
    const target = value.trim();
    await ipc('connect_device', { address: target });
    await app.selectConnectedDevice(target);
}
async function reconnect(device: DeviceInfo) {
    if (deviceBusy(device.serial)) {
        return;
    }
    const { serial } = device;
    reconnecting.value = serial;
    try {
        if (device.state !== 'device' && serial.includes(':')) {
            await attempt(() => connectAddress(serial), '设备已连接');
            return;
        }
        if (!app.devices.some((item) => item.serial === serial)) {
            await app.refreshDevices();
            const detected = app.devices.find((item) => item.serial === serial);
            if (detected?.state === 'device') {
                app.selectedSerial = serial;
                return;
            }
            if (!detected) {
                openConnection(/^(emulator-|adb-)/.test(serial) ? 'connect' : 'usb');
                return;
            }
        }
        await attempt(async () => {
            await ipc('reconnect_device', { serial });
            await app.selectConnectedDevice(serial);
        }, '设备已重连');
    } finally {
        reconnecting.value = '';
    }
}
async function handleDeviceCommand(command: string) {
    const device = menuDevice.value;
    if (!device || menuDisabled.value) {
        return;
    }
    if (command === 'reconnect') {
        await reconnect(device);
        return;
    }
    if (command === 'delete') {
        const { serial } = device;
        const name = app.deviceName(serial);
        const label = name === serial ? serial : `${name}（${serial}）`;
        await attempt(async () => {
            await ElMessageBox.confirm(
                `从“我的设备”删除 ${label}？仅删除本地设备记录，保留任务、计划和运行记录。`,
                '删除设备',
                { type: 'warning', confirmButtonText: '确认删除', cancelButtonText: '取消' },
            );
            busy.value = true;
            try {
                await app.deleteDevice(serial);
            } finally {
                busy.value = false;
            }
        }, '设备已删除');
    }
}
async function connect() {
    busy.value = true;
    await attempt(async () => {
        if (connectionTab.value === 'pair') {
            await ipc('pair_device', { address: pairingAddress.value, code: code.value });
            await app.refreshDevices();
        } else {
            await connectAddress(address.value);
            connecting.value = false;
        }
    }, connectionTab.value === 'pair' ? '配对完成，请使用连接端口连接' : '设备已连接并保存');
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
  <header class="page-heading">
    <h1>设备工作台</h1>
    <div class="actions">
      <el-button @click="app.refreshDevices"><Icon name="refresh" :size="16" />刷新设备</el-button
      ><el-button type="primary" @click="openConnection()"
        ><Icon name="plus" :size="17" />连接设备</el-button
      >
    </div>
  </header>
  <div class="stats-grid">
    <div class="stat-card">
      <div class="stat-icon blue"><Icon name="phone" /></div>
      <div>
        <span>在线设备</span><strong>{{ app.connected.length }}<small>台</small></strong>
      </div>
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
    <section class="panel device-list" @keydown.esc="closeDeviceMenu">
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
        <el-button @click="openConnection()"><Icon name="plus" :size="15" />添加设备</el-button>
      </div>
        <div
            v-for="device in knownDevices"
            :key="device.serial"
            :class="['device-card', { selected: app.selectedSerial === device.serial }]"
            @contextmenu.prevent.stop="openDeviceMenu($event, device.serial)"
        >
            <button
                type="button"
                class="device-select"
                aria-haspopup="menu"
                :title="`${app.deviceName(device.serial)} · ${device.serial}`"
                @click="app.selectedSerial = device.serial"
            >
                <span class="device-symbol"><Icon name="phone" :size="27" /></span>
                <div>
                    <strong>{{ app.deviceName(device.serial) }}</strong>
                    <small>{{ device.serial }}</small>
                    <span>
                        <span class="status-dot" :class="device.state === 'device' ? 'good' : 'muted'" />
                        {{ reconnecting === device.serial ? '重连中…' : statusNames[device.state] || device.state }}
                        <template v-if="device.androidVersion">· Android {{ device.androidVersion }}</template>
                    </span>
                </div>
            </button>
            <el-button
                v-if="device.state !== 'device'"
                size="small"
                type="primary"
                plain
                :loading="reconnecting === device.serial"
                :disabled="deviceBusy(device.serial)"
                @click="reconnect(device)"
            >
                {{ device.serial.includes(':') ? '连接' : '连接指引' }}
            </el-button>
        </div>
        <el-dropdown
            v-if="menuDevice"
            :key="menuDevice.serial"
            ref="deviceMenu"
            trigger="contextmenu"
            virtual-triggering
            :virtual-ref="menuAnchor"
            placement="bottom-start"
            :show-arrow="false"
            @command="handleDeviceCommand"
        >
            <template #dropdown>
                <el-dropdown-menu class="device-menu">
                    <el-dropdown-item command="reconnect" :disabled="menuDisabled">
                        <Icon name="refresh" :size="16" />重连
                    </el-dropdown-item>
                    <el-dropdown-item command="delete" :disabled="menuDisabled" class="device-delete">
                        <Icon name="trash" :size="16" />删除
                    </el-dropdown-item>
                </el-dropdown-menu>
            </template>
        </el-dropdown>
        <div class="device-tip">
            <Icon name="info" :size="16" />
            <p>右键点击设备可重连或删除。USB 设备需插线并授权，无线端口变化后请重新添加地址。</p>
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
        :serial="selected?.state === 'device' && reconnecting !== app.selectedSerial ? app.selectedSerial : ''"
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
