import { computed, onUnmounted, ref, shallowRef, watch } from 'vue';
import { ElMessage, ElMessageBox } from 'element-plus';
import { open } from '@tauri-apps/plugin-dialog';
import type { MatchMode, ScaleInfo } from '../../matching';
import { referencedAssets } from '../../calibration';
import { attempt, ipc, native, useAppStore } from '../../store';
import type { AssetDefinition, Rect } from '../../types';

type Phase = 'library' | 'setup' | 'starting' | 'live' | 'paused' | 'snapshot' | 'video' | 'drain' | 'scan' | 'review';
type Mode = 'single' | 'continuous' | 'video';
export const VIDEO_EXTENSIONS = ['mp4', 'mov', 'm4v', '3gp', 'mkv', 'webm', 'avi'];
interface Detail extends ScaleInfo {
    requiresReview?: boolean;
    pixelScore?: number;
    weightedScore?: number;
    support?: number;
    inliers?: number;
    edgeScore?: number;
    dynamicCells?: number;
    sampleCount?: number;
    learnedMask?: string;
}
interface Match extends Detail {
    boxes?: Rect[];
    time?: number;
    score?: number;
    width?: number;
    height?: number;
    dense?: boolean;
    error?: string;
    frame?: number;
}
interface Progress {
    phase?: Exclude<Phase, 'library' | 'setup' | 'review'> | 'error' | 'done' | 'cancelled';
    width?: number;
    height?: number;
    preview?: string;
    previewTime?: number;
    kept?: number;
    elapsed?: number;
    duration?: number;
    videoBytes?: number;
    frames?: number;
    bytes?: number;
    threads?: number;
    learnedGroups?: number;
    learnedHits?: number;
    duplicateFrames?: number;
    regionalFrames?: number;
    progress?: number;
    backlog?: number;
    problem?: string;
    reason?: string;
    incomplete?: boolean;
    results?: Record<string, Match>;
}
export interface Row extends AssetDefinition {
    detail: Detail;
    learn: boolean;
    phase: 'search' | 'hit' | 'check';
    score: number;
    chosen: boolean;
    reviewed: boolean;
    skipped: boolean;
    round: number;
    passId: string;
    videoName?: string;
    time: number;
    boxes: Rect[];
    frameWidth: number;
    frameHeight: number;
    dense?: boolean;
    error?: string;
    other: boolean;
}

export function stamp(seconds: number, precise = false): string {
    const part = (value: number) => String(Math.floor(value)).padStart(2, '0');
    const ms = Math.round(seconds * 1000);
    const time = part(ms / 60000) + ':' + part(ms / 1000 % 60);
    return precise ? time + '.' + String(ms % 1000).padStart(3, '0') : time;
}

export function scoreOf(row: Row) {
    return row.score ? (Math.floor(row.score * 1000) / 10).toFixed(1) + '%' : '—';
}

export function classify(row: Row) {
    if (row.phase === 'hit' || row.reviewed) {
        return 'hit';
    }
    return row.phase === 'check' ? 'check' : 'miss';
}

export function status(row: Row) {
    if (row.error) {
        return '异常';
    }
    if (row.reviewed) {
        return '已复核';
    }
    if (row.skipped) {
        return '已跳过';
    }
    if (row.phase === 'hit') {
        return '高可信';
    }
    if (row.phase === 'check') {
        return row.other ? '多处相似' : '待复核';
    }
    return '未找到';
}

function observation(asset: AssetDefinition, passId: string, round: number, match: Match = {}): Row {
    const score = match.score ?? 0;
    const boxes = match.boxes ?? [];
    const hit = score >= 0.95 && boxes.length === 1 && !match.requiresReview;
    return {
        ...asset, score, boxes, round, passId, other: boxes.length > 1,
        detail: match, learn: !!match.learnedMask,
        phase: hit ? 'hit' : boxes.length ? 'check' : 'search',
        chosen: hit, reviewed: false, skipped: false, time: match.time ?? 0,
        frameWidth: match.width ?? 0, frameHeight: match.height ?? 0,
        dense: match.dense, error: match.error,
    };
}

// Supplementary passes never mutate the earlier selection until they finish.
function better(previous: Row, next: Row) {
    if (previous.phase === 'hit' || previous.reviewed) {
        return previous;
    }
    if (previous.boxes.length && next.error) {
        return previous;
    }
    if (previous.error || next.error || (previous.phase === 'search' && next.boxes.length)) {
        return next;
    }
    if ((previous.boxes.length === 1) !== (next.boxes.length === 1)) {
        return next.boxes.length === 1 ? next : previous;
    }
    return next.score > previous.score ? next : previous;
}

export function useVerification(props: { filtered: AssetDefinition[]; scopeName: string }) {
    const app = useAppStore();
    const phase = ref<Phase>('library');
    const mode = ref<Mode>('continuous');
    const matchMode = ref<MatchMode>('smart');
    const scales = ref([1]);
    const device = ref('');
    const deviceLocked = ref(false);
    const videoPath = ref('');
    const picking = ref(false);
    const isVideo = computed(() => mode.value === 'video');
    const videoName = computed(() => videoPath.value.split(/[\\/]/).pop() || '');
    const range = ref('all');
    const taskId = ref<string>();
    const specified = ref<string[]>([]);
    const fromReview = ref(false);
    const round = ref(0);
    const summary = ref('');
    const queued = ref<Row[]>([]);
    const work = ref<Row[]>([]);
    const recent = ref<Row>();
    const looking = ref<'waiting' | 'found' | 'errors'>('waiting');
    const stats = shallowRef<Progress>({});
    const previewing = ref(false);
    const saving = ref(false);
    const library = computed(() => app.assets);
    const pending = computed(() => library.value.filter(row => !row.calibrated));
    const busy = computed(() => !['setup', 'library', 'review'].includes(phase.value));
    const chosen = computed(() => queued.value.filter(row => classify(row) === 'hit' && row.chosen));
    const waiting = computed(() => queued.value.filter(row => classify(row) !== 'hit'));
    const found = computed(() => work.value.filter(row => row.phase === 'hit'));
    const todo = computed(() => work.value.filter(row => row.phase !== 'hit' && !row.error));
    const failures = computed(() => work.value.filter(row => row.error));
    const count = computed(() => work.value.length);
    const elapsed = computed(() => stats.value.elapsed ?? 0);
    const kept = computed(() => stats.value.kept ?? 0);
    const size = computed(() => (stats.value.bytes ?? 0) / 1048576);
    const warning = computed(() => mode.value === 'continuous' && (size.value >= 230.4 || elapsed.value >= 270));
    const deviceNames = computed(() => Object.fromEntries(app.connected.map(item => {
        const name = app.profiles.find(profile => profile.serial === item.serial)?.name || item.model;
        return [item.serial, name && name !== item.serial ? name + ' · ' + item.serial : item.serial];
    })));
    const online = computed(() => app.connected.some(item => item.serial === device.value));
    const occupied = computed(() => app.running.some(run => run.deviceSerial === device.value));
    const source = computed(() => isVideo.value ? { videoPath: videoPath.value } : { serial: device.value });
    const ready = computed(() => isVideo.value ? !!videoPath.value : online.value && !occupied.value);
    const scopes = computed(() => {
        if (fromReview.value) {
            const ids = new Set(specified.value);
            return [{ key: 'pick', name: '上轮待补采素材', rows: pending.value.filter(row => ids.has(row.id)) }];
        }
        const rows = [
            { key: 'all', name: '全部待校准素材', rows: pending.value },
            { key: 'filtered', name: props.scopeName || '当前筛选中的待校准素材', rows: props.filtered.filter(row => !row.calibrated) },
        ];
        for (const task of app.tasks) {
            const refs = referencedAssets(task, app.tasks, library.value);
            rows.push({
                key: 'task:' + task.id,
                name: '任务 · ' + task.name,
                rows: refs.assets.filter(row => !row.calibrated),
            });
        }
        return rows;
    });
    const targets = computed(() => scopes.value.find(item => item.key === range.value)?.rows ?? []);
    const canStart = computed(() => phase.value === 'setup' && ready.value && !!targets.value.length
        && !!scales.value.length && !previewing.value && !picking.value && (!isVideo.value || !!stats.value.preview));
    const passes = new Set<string>();
    let active = '';
    let timer: ReturnType<typeof setTimeout> | undefined;
    let revision = 0;
    let previewRequest = 0;
    let previousMode: Mode = 'continuous';
    let previousVideo = '';
    let previousStats: Progress = {};

    async function chooseVideo(): Promise<void> {
        if (!native) {
            ElMessage.info('请在桌面应用中选择本地录屏视频。');
            return;
        }
        if (picking.value) {
            return;
        }
        const version = revision;
        picking.value = true;
        try {
            const path = await attempt(() => open({
                title: '选择录屏视频',
                multiple: false,
                filters: [{ name: '录屏视频', extensions: VIDEO_EXTENSIONS }],
            }));
            if (!path || version !== revision || phase.value !== 'setup' || !isVideo.value) {
                return;
            }
            if (videoPath.value === path) {
                await preview();
            } else {
                videoPath.value = path;
            }
        } finally {
            picking.value = false;
        }
    }

    async function preview() {
        const request = ++previewRequest;
        stats.value = {};
        previewing.value = false;
        if (!ready.value) {
            return;
        }
        previewing.value = true;
        try {
            const result = await ipc<Progress>('verification_preview', source.value);
            if (request === previewRequest) {
                stats.value = result;
            }
        } catch (error) {
            if (request === previewRequest) {
                stats.value = { problem: String(error) };
            }
        } finally {
            if (request === previewRequest) {
                previewing.value = false;
            }
        }
    }
    watch(deviceNames, names => {
        if (phase.value === 'setup' && !deviceLocked.value && !device.value) {
            device.value = names[app.selectedSerial] ? app.selectedSerial : app.connected[0]?.serial ?? '';
        }
    });
    watch([phase, source, ready], () => {
        if (phase.value === 'setup') {
            void preview();
        } else {
            previewRequest++;
        }
    });

    function setup(kind: Mode = app.connected.length ? 'continuous' : 'video', ids: string[] = []) {
        fromReview.value = ids.length > 0;
        if (fromReview.value) {
            previousMode = mode.value;
            previousVideo = videoPath.value;
            previousStats = stats.value;
        } else {
            deviceLocked.value = false;
            device.value = deviceNames.value[app.selectedSerial] ? app.selectedSerial : app.connected[0]?.serial ?? '';
            round.value = 0;
            matchMode.value = 'smart';
            scales.value = [1];
            taskId.value = undefined;
        }
        videoPath.value = '';
        mode.value = kind;
        specified.value = ids;
        range.value = ids.length ? 'pick' : props.scopeName ? 'filtered' : 'all';
        phase.value = 'setup';
    }

    function supplement(rows: Row[]) {
        if (!saving.value) {
            setup(isVideo.value ? 'video' : 'continuous', rows.filter(row => classify(row) !== 'hit').map(row => row.id));
        }
    }

    async function release(id: string) {
        if (!id) {
            return;
        }
        passes.delete(id);
        try {
            await ipc('verification_action', { id, action: 'release' });
        } catch (error) {
            ElMessage.error(String(error));
        }
    }

    function dispose() {
        revision++;
        previewRequest++;
        clearTimeout(timer);
        active = '';
        for (const id of passes) {
            void release(id);
        }
        queued.value = [];
        work.value = [];
        stats.value = {};
        previousStats = {};
        previousVideo = '';
        videoPath.value = '';
        recent.value = undefined;
        phase.value = 'library';
    }
    onUnmounted(dispose);

    function restore() {
        revision++;
        clearTimeout(timer);
        void release(active);
        active = '';
        work.value = [];
        if (fromReview.value) {
            stats.value = previousStats;
            videoPath.value = previousVideo;
            mode.value = previousMode;
            fromReview.value = false;
            phase.value = 'review';
        } else {
            phase.value = 'setup';
        }
    }

    async function discard() {
        if (saving.value) {
            return;
        }
        if (phase.value !== 'setup') {
            const version = revision;
            try {
                await ElMessageBox.confirm(
                    fromReview.value ? '仅放弃本轮补采，上一轮的结果和勾选会保留。' : '退出后将清除临时画面，本次结果不会写入素材库。',
                    fromReview.value ? '放弃本轮补采？' : '退出验证？',
                    { confirmButtonText: '确认放弃', cancelButtonText: '继续验证', type: 'warning' },
                );
            } catch {
                return;
            }
            if (version !== revision) {
                return;
            }
        }
        if (fromReview.value) {
            restore();
        } else {
            dispose();
        }
    }

    function finish(result: Progress) {
        revision++;
        round.value++;
        const current = new Map(work.value.map(row => [row.id, row]));
        if (fromReview.value) {
            queued.value = queued.value.map(row => {
                const next = current.get(row.id);
                return next ? better(row, next) : row;
            });
        } else {
            queued.value = work.value;
        }
        const keep = new Set(queued.value.filter(row => row.boxes.length).map(row => row.passId));
        for (const id of passes) {
            if (!keep.has(id)) {
                void release(id);
            }
        }
        const errors = work.value.filter(row => row.error).length;
        const message = result.incomplete ? '已停止处理，结果不完整'
            : found.value.length === count.value ? '全部可靠命中' : '验证完成';
        summary.value = [result.reason, message, errors ? errors + ' 项异常' : ''].filter(Boolean).join(' · ');
        active = '';
        if (!isVideo.value) {
            deviceLocked.value = true;
        }
        previousVideo = '';
        previousStats = {};
        fromReview.value = false;
        phase.value = 'review';
    }

    async function poll(id: string, version: number) {
        try {
            const result = await ipc<Progress>('verification_status', { id });
            if (version !== revision) {
                return;
            }
            if (result.phase === 'error' || result.phase === 'cancelled') {
                throw new Error(result.problem || '验证已中断');
            }
            if (isVideo.value && result.phase === 'starting' && !result.preview) {
                result.preview = stats.value.preview;
                result.width = stats.value.width;
                result.height = stats.value.height;
                result.duration = stats.value.duration;
            }
            stats.value = result;
            for (const row of work.value) {
                const match = result.results?.[row.id];
                if (match && ((match.score ?? 0) !== row.score || match.error !== row.error
                    || match.learnedMask !== row.detail.learnedMask || match.requiresReview !== row.detail.requiresReview
                    || (match.boxes?.length ?? 0) !== row.boxes.length)) {
                    Object.assign(row, observation(row, id, round.value + 1, match));
                    if (row.boxes.length) {
                        recent.value = row;
                    }
                }
            }
            if (result.phase === 'done') {
                finish(result);
                return;
            }
            phase.value = result.phase ?? 'starting';
            timer = setTimeout(() => poll(id, version), 350);
        } catch (error) {
            if (version === revision) {
                restore();
                ElMessage.error(String(error));
            }
        }
    }

    async function start() {
        if (!canStart.value) {
            return;
        }
        const version = ++revision;
        if (!fromReview.value) {
            taskId.value = range.value.startsWith('task:') ? range.value.slice(5) : undefined;
        }
        work.value = targets.value.map(row => ({
            ...observation(row, '', round.value + 1),
            videoName: isVideo.value ? videoName.value : undefined,
        }));
        looking.value = 'waiting';
        recent.value = undefined;
        if (!isVideo.value) {
            stats.value = {};
        }
        phase.value = 'starting';
        try {
            const id = await ipc<string>('verification_start', {
                ...source.value, ids: work.value.map(row => row.id),
                single: mode.value === 'single', taskId: taskId.value ?? null,
                options: { matchMode: matchMode.value, scales: scales.value },
            });
            if (revision !== version) {
                await release(id);
                return;
            }
            active = id;
            passes.add(id);
            void poll(id, version);
        } catch (error) {
            if (version === revision) {
                restore();
                ElMessage.error(String(error));
            }
        }
    }

    async function action(command: 'finish' | 'reconnect' | 'stopScan') {
        try {
            await ipc('verification_action', { id: active, action: command });
        } catch (error) {
            ElMessage.error(String(error));
        }
    }

    async function save() {
        if (saving.value || !chosen.value.length) {
            return;
        }
        saving.value = true;
        try {
            const result = await ipc<{ saved: number; skipped: string[] }>('verification_save', {
                selections: chosen.value.map(row => ({
                    assetId: row.id, passId: row.passId, reviewed: row.reviewed, learn: row.learn,
                })),
            });
            dispose();
            ElMessage.success('已保存 ' + result.saved + ' 个素材的校准结果');
            if (result.skipped.length) {
                void ElMessageBox.alert('以下素材已变更、移除或校准，本次未覆盖。' + result.skipped.join('、'),
                    '跳过 ' + result.skipped.length + ' 项', { type: 'warning' });
            }
            await app.refresh();
        } catch (error) {
            ElMessage.error(String(error));
        } finally {
            saving.value = false;
        }
    }

    return {
        library, pending, phase, mode, matchMode, scales, device, deviceNames, range, scopes, targets, queued, waiting, chosen,
        found, todo, failures, count, looking, fromReview, round, elapsed, size, kept, recent, summary, stats, busy,
        warning, online, occupied, previewing, saving, setup, start, action, supplement, discard, save, preview,
        isVideo, videoName, deviceLocked, picking, chooseVideo, canStart,
    };
}
