export const matchModes = {
    smart: '智能适配',
    original: '原始尺寸',
    manual: '指定倍率',
    feature: '特征匹配',
    legacy: '相对倍率（兼容）',
};

export type MatchMode = keyof typeof matchModes;

export function currentMatchMode(params: { matchMode?: MatchMode; scales?: number[] }): MatchMode {
    if (params.matchMode) {
        return params.matchMode;
    }
    if (params.scales && (params.scales.length !== 1 || params.scales[0] !== 1)) {
        return 'legacy';
    }
    return 'smart';
}

export function parseScales(text: string) {
    const values = text.split(/[,，]/).map(value => Number(value.trim()));
    if (values.length > 32 || values.some(value => !Number.isFinite(value) || value < 0.1 || value > 5)) {
        return [];
    }
    return values;
}

const methods: Record<string, string> = {
    ...matchModes,
    cached: '历史倍率',
    learned: '同目录学习倍率',
    geometry: '分辨率适配',
    sweep: '多尺度搜索',
    refined: '精细搜索',
};

export interface ScaleInfo {
    scaleX?: number;
    scaleY?: number;
    method?: string;
    suggestedScale?: { x: number; y: number };
}

export function scaleLabel(result: ScaleInfo) {
    const x = result.scaleX ?? result.suggestedScale?.x;
    const y = result.scaleY ?? result.suggestedScale?.y;
    if (!x || !y) {
        return '';
    }
    const factor = (value: number) => Number(value.toFixed(3)) + '×';
    const scale = x === y ? factor(x) : '横 ' + factor(x) + ' / 纵 ' + factor(y);
    const method = methods[result.method ?? ''];
    return method ? method + ' · ' + scale : scale;
}
