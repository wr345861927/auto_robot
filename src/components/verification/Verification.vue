<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { assetLabel, assetMatches } from '../../assetLibrary';
import type { AssetDefinition } from '../../types';
import Icon from '../Icon.vue';
import MatchOptions from '../MatchOptions.vue';
import Review from './Review.vue';
import AssetImage from '../AssetImage.vue';
import Scene from './Scene.vue';
import { useVerification, scoreOf, stamp, VIDEO_EXTENSIONS, type Row } from './session';
import './verification.css';

const props = defineProps<{ filtered: AssetDefinition[]; scopeName: string }>();
const {
    library, pending, phase, mode, matchMode, scales, device, deviceNames, range, scopes, targets, queued, waiting, chosen,
    found, todo, failures, count, looking, fromReview, round, elapsed, size, kept, recent, summary, stats, busy,
    warning, online, occupied, previewing, saving, setup, start, action, supplement, discard, save, preview,
    isVideo, videoName, deviceLocked, picking, chooseVideo, canStart,
} = useVerification(props);

const zoom = ref<{ scene: string; row?: Row }>();
const showScope = ref(false);
const scopeSearch = ref('');
const scopeList = computed(() => targets.value.filter(row => assetMatches(row, scopeSearch.value)));
const needsRetry = computed(() => waiting.value.filter(row => !row.skipped));
const liveItems = computed(() => {
    if (looking.value === 'errors') {
        return failures.value;
    }
    return looking.value === 'waiting' ? todo.value : found.value;
});
const isLive = computed(() => phase.value === 'live' || phase.value === 'paused');
const single = computed(() => mode.value === 'single');
const isSetup = computed(() => phase.value === 'setup');
const isReview = computed(() => phase.value === 'review');
const isScan = computed(() => phase.value === 'scan' || phase.value === 'drain' || phase.value === 'video');
const sourceLabel = computed(() => {
    const label = isVideo.value ? videoName.value || '本地录屏' : deviceNames.value[device.value] || device.value || '未连接设备';
    return isReview.value && round.value > 1 ? '本轮 · ' + label : label;
});
const videoNote = computed(() => {
    if (!isSetup.value) {
        return '画面位置 · ' + stamp(stats.value.previewTime ?? 0, true);
    }
    if (!stats.value.videoBytes) {
        return '无需连接设备';
    }
    const duration = stats.value.duration ? stamp(stats.value.duration, true) + ' · ' : '';
    return duration + (stats.value.videoBytes / 1048576).toFixed(2) + ' MB';
});
const captureInfo = computed(() => {
    if (isVideo.value) {
        return '已读 ' + (stats.value.frames ?? 0) + ' 帧';
    }
    return single.value ? '单张截图' : stamp(elapsed.value) + ' · ' + kept.value + ' 帧';
});
const footerNote = computed(() => {
    if (isVideo.value) {
        return '仅在本机读取画面 · 不上传、不修改原视频';
    }
    return single.value ? '仅在本机处理截图' : '本地临时录屏 · 无音频 · 最长 5 分钟 / 256 MB';
});
const previewLabel = computed(() => {
    if (isVideo.value) {
        return isSetup.value ? '录屏首帧' : '录屏画面';
    }
    return phase.value === 'paused' ? '最后一帧' : isSetup.value ? '设备预览' : isLive.value ? '实时画面' : '已采集画面';
});
const dimensions = computed(() => stats.value.width ? stats.value.width + ' × ' + stats.value.height : '');
const step = computed(() => isSetup.value ? 1 : isReview.value ? 3 : 2);
const progress = computed(() => isScan.value ? stats.value.progress ?? 0
    : Math.round(found.value.length * 100 / Math.max(1, count.value)));
const optimization = computed(() => {
    const { learnedGroups, learnedHits, duplicateFrames, regionalFrames } = stats.value;
    const parts: string[] = [];
    if (learnedGroups || learnedHits) {
        parts.push(learnedHits ? '学习倍率命中 ' + learnedHits + ' 项' : '已学习 ' + learnedGroups + ' 组倍率');
    }
    if (duplicateFrames) {
        parts.push('跳过重复画面 ' + duplicateFrames + ' 帧');
    }
    if (regionalFrames) {
        parts.push('局部检查 ' + regionalFrames + ' 帧');
    }
    return parts.join(' · ');
});
const headline = computed(() => {
    if (isReview.value) {
        return '验证结果';
    }
    if (isSetup.value && fromReview.value) {
        return '补采素材';
    }
    return single.value ? '验证当前页' : '自动验证';
});
const liveTitle = computed(() => {
    switch (phase.value) {
        case 'starting':
            if (isVideo.value) {
                return '正在打开录屏视频';
            }
            return single.value ? '正在获取设备截图' : '正在连接设备';
        case 'video':
            return '正在匹配录屏画面';
        case 'paused':
            return '设备连接中断，已暂停采集';
        case 'drain':
            return isVideo.value ? '正在分析命中画面' : '正在处理已保留的画面';
        case 'scan':
            return '正在补扫 ' + todo.value.length + ' 个素材';
        case 'snapshot':
            return '正在验证当前画面';
        default:
            return '正在采集并匹配';
    }
});
const hint = computed(() => {
    if (isVideo.value) {
        if (phase.value === 'scan') {
            return '正在逐帧补扫尚未可靠命中的素材，已跳过重复画面。';
        }
        if (phase.value === 'drain') {
            return '正在对照相邻帧，识别素材中的动态区域。';
        }
        return '优先匹配变化明显的画面。全部可靠命中后会提前结束。';
    }
    if (phase.value === 'paused') {
        return (stats.value.problem || '设备断连') + '。画面已保留，可重连同一设备或结束采集。';
    }
    if (isScan.value) {
        return '已停止录屏。只查找尚未可靠命中的素材，已命中项不再参与。';
    }
    if (single.value) {
        return '只匹配这一张截图，未出现的素材可在结果中补采。';
    }
    if (warning.value) {
        return '接近采集上限。到达 5 分钟或 256 MB 后将自动结束并补扫。';
    }
    return '在手机上依次打开目标页面，每页建议停留半秒。';
});
const previewHint = computed(() => {
    if (isVideo.value) {
        if (stats.value.problem) {
            return stats.value.problem;
        }
        return videoName.value ? '正在读取录屏画面…' : '选择录屏视频后可预览首帧';
    }
    if (!online.value) {
        return '请连接手机并选择在线设备';
    }
    if (occupied.value) {
        return '设备有任务运行或排队，请先停止任务';
    }
    return stats.value.problem || (previewing.value ? '正在获取预览…' : '等待设备画面…');
});
function showTargets() {
    scopeSearch.value = '';
    showScope.value = true;
}
function showLarge(scene: string, row?: Row) {
    zoom.value = { scene, row };
}
watch(phase, () => {
    showScope.value = false;
    zoom.value = undefined;
});
</script>
<template>
    <el-button :disabled="!pending.length" @click="setup('single')">
        <Icon name="screen" :size="16" />验证当前页
    </el-button>
    <el-button type="primary" :disabled="!pending.length" @click="setup()">
        <Icon name="scan" :size="17" />自动验证
    </el-button>
    <el-dialog append-to-body modal-class="asset-verification"
        v-if="phase !== 'library'" :model-value="true" :title="headline" :show-close="false"
        :before-close="() => discard()" :close-on-click-modal="false"
        :class="['verify', { results: isReview, working: busy }]" align-center destroy-on-close
    >
        <template #header="{ titleId }">
            <div class="dialog-title">
                <h2 :id="titleId">{{ headline }}</h2>
                <div class="stepper" aria-label="验证阶段">
                    <template v-for="(title, i) in ['选择范围', isVideo ? '录屏匹配' : single ? '截图匹配' : '采集与匹配', '确认结果']" :key="i">
                        <Icon v-if="i" name="chevron" :size="12" />
                        <span :class="{ current: step === i+1, done: step > i+1 }" :aria-current="step === i+1 ? 'step' : undefined">
                            <b><Icon v-if="step > i+1" name="check" :size="12" />{{ step > i+1 ? '' : i+1 }}</b>
                            {{ title }}
                        </span>
                    </template>
                </div>
                <span class="narrow-summary" v-if="isReview">{{ summary }}</span>
                <span class="source-label" :title="sourceLabel">{{ sourceLabel }}</span>
                <button class="close-button" aria-label="关闭验证窗口" @click="discard"><Icon name="close" :size="18" /></button>
            </div>
        </template>

        <div v-if="!isReview" class="capture-body">
            <section class="device-preview">
                <div class="preview-label">
                    <span><span class="status-dot" :class="phase === 'paused' || !stats.preview ? 'muted' : 'good'"></span>
                        {{ previewLabel }}
                    </span>
                    <span>{{ dimensions }}</span>
                </div>
                <div class="device-image">
                    <Scene v-if="stats.preview" :scene="stats.preview" :offline="phase === 'paused'" @zoom="showLarge(stats.preview)" />
                    <div v-else class="none" role="status">
                        <Icon v-if="isVideo && !videoName" name="play" :size="32" />
                        {{ previewHint }}
                    </div>
                </div>
                <span v-if="isVideo" class="device-note">{{ videoNote }}</span>
                <el-button v-else-if="isSetup" link :loading="previewing" :disabled="!online || occupied" @click="preview">
                    <Icon name="refresh" :size="14" />刷新预览
                </el-button>
                <span v-else class="device-note">仅预览 · 请在手机上操作</span>
            </section>

            <section v-if="isSetup" class="form-content">
                <div class="mode-options" role="group" aria-label="验证方式">
                    <button type="button" :aria-pressed="mode === 'continuous'" @click="mode = 'continuous'">
                        <Icon name="scan" :size="19" />连续采集
                    </button>
                    <button type="button" :aria-pressed="single" @click="mode = 'single'">
                        <Icon name="screen" :size="18" />仅当前页
                    </button>
                    <button type="button" :aria-pressed="isVideo" @click="mode = 'video'">
                        <Icon name="play" :size="18" />录屏视频
                    </button>
                </div>
                <p class="sub" v-if="single">采集一张设备截图，验证这张图中出现的素材。不会录屏。</p>
                <p class="sub" v-else-if="isVideo">按视频分辨率匹配。建议使用未裁剪、无窗口边框的全屏录制。</p>
                <p class="sub" v-else>依次打开目标页面。自动跳过重复画面，局部变化时优先检查变化区域。</p>
                <div v-if="isVideo" class="field">
                    <label for="video-input">录屏文件 <span>{{ VIDEO_EXTENSIONS.join(' / ').toUpperCase() }}</span></label>
                    <button id="video-input" class="video-input" type="button" :disabled="picking"
                        :title="videoName || '选择录屏视频'" @click="chooseVideo">
                        <Icon name="folder" :size="17" />
                        <span>{{ videoName || '选择本地录屏视频' }}</span>
                        <b>{{ videoName ? '更换视频' : '选择视频' }}</b>
                    </button>
                </div>
                <div v-else class="field">
                    <label for="device-input">验证设备</label>
                    <el-select id="device-input" placeholder="请选择在线设备" v-model="device" :disabled="deviceLocked" aria-label="验证设备">
                        <el-option v-for="(name, id) in deviceNames" :key="id" :label="name" :value="id" />
                    </el-select>
                </div>
                <div class="field">
                    <label for="scope-input">验证范围 <span>已跳过 {{ library.length - pending.length }} 个已校准素材</span></label>
                    <el-select id="scope-input" filterable v-model="range" :disabled="fromReview" aria-label="验证范围">
                        <el-option v-for="item in scopes" :key="item.key" :disabled="!item.rows.length"
                            :label="item.name + '（' + item.rows.length + '）'" :value="item.key" />
                    </el-select>
                </div>
                <div class="scope-preview" aria-label="本轮素材">
                    <el-tooltip v-for="item in targets.slice(0, 7)" :key="item.id" :content="assetLabel(item)" placement="top" :show-after="200">
                        <span class="crop-holder"><AssetImage :item="item" :size="30" :width="32" /></span>
                    </el-tooltip>
                    <button v-if="targets.length > 7" class="more-assets" aria-label="查看本轮全部素材"
                        @click="showTargets">+{{ targets.length - 7 }}</button>
                </div>
                <MatchOptions v-model:mode="matchMode" v-model:scales="scales" />
                <div class="rule-box">
                    <Icon name="info" :size="17" />
                    <div>
                        <b>{{ fromReview ? '仅补采所选素材' : '首次可靠命中即停止查找该素材' }}</b>
                        <p>{{ fromReview ? '上轮的命中和勾选都会保留。' : '原图匹配分数达到 95% 且位置唯一时预选，保存后才更新素材库。' }}</p>
                        <p v-if="matchMode === 'smart'">同目录有 3 张不同图片可靠命中且倍率接近时，优先尝试该倍率。未命中会继续搜索其他倍率。</p>
                    </div>
                </div>
            </section>

            <section v-else class="live-content">
                <div class="live-title">
                    <span v-if="phase === 'live'" class="rec-dot"></span>
                    <Icon v-else :name="phase === 'paused' ? 'wifi' : 'scan'" :size="18" />
                    <h3 aria-live="polite">{{ liveTitle }}</h3>
                    <strong class="time">
                        {{ stamp(elapsed) }}<template v-if="isVideo && stats.duration"> / {{ stamp(stats.duration) }}</template>
                    </strong>
                </div>
                <p class="sub" :class="{ warn: warning || phase === 'paused' }">{{ hint }}</p>
                <div class="numbers">
                    <span v-if="isLive">已可靠命中 <b>{{ found.length }}</b> / {{ count }} 个</span>
                    <span v-else>{{ isScan ? '处理进度' : '可靠命中比例' }} <b>{{ progress }}%</b></span>
                    <span v-if="isVideo">{{ captureInfo }} · 可靠命中 {{ found.length }} / {{ count }} 个</span>
                    <span v-else-if="!single">保留 {{ kept }} 帧 · {{ size.toFixed(1) }} MB</span>
                    <span v-else>{{ stats.frames || stats.preview ? '已获取 1 张截图' : '正在获取截图' }}</span>
                </div>
                <div class="progress" role="progressbar" :aria-label="isLive ? '可靠命中比例' : '当前处理进度'"
                    :aria-valuenow="progress" aria-valuemin="0" aria-valuemax="100">
                    <div :style="{ width: progress + '%' }"></div>
                </div>
                <div class="live-label">
                    <div class="compact-tabs">
                        <button :aria-pressed="looking === 'waiting'" @click="looking = 'waiting'">仍在查找 {{ todo.length }}</button>
                        <button :aria-pressed="looking === 'found'" @click="looking = 'found'">已命中 {{ found.length }}</button>
                        <button v-if="failures.length" :aria-pressed="looking === 'errors'" @click="looking = 'errors'">异常 {{ failures.length }}</button>
                    </div>
                    <el-tooltip content="多个线程共享画面并行匹配不同素材，已可靠命中的素材退出队列。" placement="top">
                        <button class="threads"><Icon name="layers" :size="15" />{{ stats.threads ? '自动 · ' + stats.threads + ' 线程' : '自动分配线程' }}</button>
                    </el-tooltip>
                </div>
                <div class="live-items">
                    <div class="live-row" v-for="row in liveItems" :key="row.id">
                        <span class="crop-holder"><AssetImage :item="row" :size="30" :width="34" /></span>
                        <div><b :title="assetLabel(row)">{{ assetLabel(row) }}</b><small v-if="row.error" :title="row.error">无法验证</small><small v-else-if="row.phase === 'check'">{{ row.other ? '多个位置' : '候选 ' + scoreOf(row) }}</small>
                            <small v-else-if="row.phase === 'hit'" class="ok-text">{{ scoreOf(row) }} · 已停止查找</small></div>
                    </div>
                    <p v-if="!liveItems.length" class="sub">{{ looking === 'found' ? '命中后，素材会移到这里。' : '正在整理验证结果…' }}</p>
                </div>
                <div class="latest">
                    <template v-if="(stats.backlog ?? 0) > 1 && isLive">仍有 {{ stats.backlog }} 张画面待处理，结束后将继续匹配。</template>
                    <template v-else-if="recent && recent.phase !== 'search'">
                        <Icon :name="recent.phase === 'hit' ? 'check' : 'target'" :size="17" />
                        {{ recent.phase === 'hit' ? '刚刚命中' : '发现候选' }} · {{ assetLabel(recent) }} · {{ scoreOf(recent) }}
                    </template>
                    <template v-else>{{ fromReview ? '上一轮的勾选已保留' : '只保留每个素材的最佳结果，确认后写入' }}</template>
                </div>
            </section>
        </div>

        <Review v-else :rows="queued" :summary="summary + ' · ' + captureInfo" :optimization="optimization" :round="round"
            @zoom="showLarge" @supplement="supplement" />

        <template #footer>
            <template v-if="isSetup">
                <span class="footer-caption">{{ footerNote }}</span>
                <el-button @click="discard">{{ fromReview ? '返回结果' : '取消' }}</el-button>
                <el-button type="primary" :disabled="!canStart" @click="start">
                    <Icon :name="single ? 'target' : 'play'" :size="15" />{{ single ? '验证当前页' : '开始验证' }}（{{ targets.length }}）
                </el-button>
            </template>
            <template v-else-if="busy">
                <span class="footer-caption">{{ stats.reason || optimization || (isVideo ? '可提前停止并查看已有结果' : isLive ? '结束后仅补扫尚未可靠命中的素材' : '无需继续操作设备') }}</span>
                <el-button link class="discard" @click="discard">放弃验证</el-button>
                <el-button v-if="phase === 'paused'" @click="action('finish')">用已有画面验证</el-button>
                <el-button v-if="phase === 'paused'" type="primary" @click="action('reconnect')">重新连接</el-button>
                <el-button v-else-if="isLive" type="primary" @click="action('finish')"><Icon name="stop" :size="15" />结束验证</el-button>
                <el-button v-else-if="isScan" @click="action('stopScan')">{{ phase === 'scan' ? '停止补扫并查看结果' : '停止处理并查看结果' }}</el-button>
            </template>
            <template v-else-if="isReview">
                <div class="footer-caption">
                    <strong>已选 {{ chosen.length }} / {{ queued.length }} 个</strong>
                    <span>未选项保持待校准，退出后清除临时画面</span>
                </div>
                <el-button link @click="discard">退出</el-button>
                <el-button v-if="needsRetry.length" @click="supplement(needsRetry)">
                    <Icon name="refresh" :size="15" />补采剩余（{{ needsRetry.length }}）
                </el-button>
                <el-button type="primary" :disabled="!chosen.length" :loading="saving" @click="save">
                    <Icon name="check" :size="16" />保存校准（{{ chosen.length }}）
                </el-button>
            </template>
        </template>
    </el-dialog>
    <el-dialog append-to-body modal-class="asset-verification" v-if="showScope" :model-value="true" width="530" align-center title="本轮验证素材" @close="showScope = false">
        <el-input v-model="scopeSearch" aria-label="搜索本轮素材" placeholder="搜索本轮素材" clearable>
            <template #prefix><Icon name="search" :size="16" /></template>
        </el-input>
        <div class="scope-list">
            <div v-for="item in scopeList" :key="item.id" class="live-row">
                <span class="crop-holder"><AssetImage :item="item" :size="30" :width="34" /></span>
                <div><b :title="assetLabel(item)">{{ assetLabel(item) }}</b><small>{{ item.width }} × {{ item.height }}</small></div>
            </div>
            <p v-if="!scopeList.length" class="sub">没有符合条件的素材</p>
        </div>
        <template #footer>
            <el-button type="primary" @click="showScope = false">返回设置</el-button>
        </template>
    </el-dialog>
    <el-dialog append-to-body modal-class="asset-verification" v-if="zoom" class="zoom-dialog" title="画面详情" :model-value="true" align-center @close="zoom = undefined">
        <Scene :scene="zoom.scene" :row="zoom.row" expanded @zoom="zoom = undefined" />
    </el-dialog>
</template>
