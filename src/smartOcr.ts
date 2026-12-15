import { validIdentifier, type Rect, type TaskDefinition } from './types';

export const readLabels = {
    text: '原文',
    number: '数字',
    first: '左值',
    second: '右值',
} as const;

export interface SmartBinding {
    label: string;
    column: number;
    variable: string;
    read: keyof typeof readLabels;
}

export interface SmartConfig {
    output: string;
    columns: number;
    bindings: SmartBinding[];
}

export interface SmartTemplate extends SmartConfig {
    id: string;
    name: string;
}

export interface SmartCell {
    text: string;
    number: number | null;
    first?: number;
    second?: number;
    bounds: Rect;
    confidence: number;
}

export interface SmartRow {
    label: string;
    labelBounds: Rect;
    values: (SmartCell | null)[];
}

export interface SmartTable {
    columns: number;
    rows: SmartRow[];
}

export interface SmartPreview {
    tables: SmartTable[];
    elapsedMs: number;
}

export function nextSmartName(task: TaskDefinition, editing?: { id: string; config: SmartConfig }): string {
    const used = new Set(Object.keys(task.variables));
    for (const node of task.nodes) {
        if (node.id === editing?.id) {
            continue;
        }
        if (node.params.output) {
            used.add(node.params.output);
        }
        if (node.type === 'setVariable') {
            used.add(node.params.name);
        }
        if (node.type === 'smartOcr') {
            for (const item of (node.params.bindings || []) as SmartBinding[]) {
                used.add(item.variable);
            }
        }
    }
    if (editing) {
        used.add(editing.config.output);
        for (const field of editing.config.bindings) {
            used.add(field.variable);
        }
    }
    const prefix = editing ? 'field' : 'table';
    let suffix = 1;
    let name = editing ? prefix + suffix : prefix;
    while (used.has(name)) {
        suffix += 1;
        name = prefix + suffix;
    }
    return name;
}

export function smartPaths(config: Partial<SmartConfig>): string[] {
    const paths = [config.output + '.found', config.output + '.data'];
    for (const item of config.bindings || []) {
        const key = item.variable;
        paths.push(key + '.found', key + '.text', key + '.confidence');
        if (item.read !== 'text') {
            paths.push(key + '.number');
        }
    }
    return paths;
}

const reserved = new Set(['true', 'false', 'null', 'and', 'or', 'AND', 'OR', '__proto__', 'constructor', 'prototype']);

export function smartError(config: Partial<SmartConfig>): string {
    const { columns, bindings, output } = config;
    if (!columns || !bindings?.length) {
        return '请先识别屏幕并选择字段';
    }
    if (!Number.isInteger(columns) || columns < 1 || columns > 32 || bindings.length > 64) {
        return '一个节点支持 1–32 个数值列、最多 64 个绑定字段';
    }
    const names = new Set<string>();
    for (const name of [output, ...bindings.map((item) => item.variable)]) {
        if (!validIdentifier(name) || reserved.has(name)) {
            return '请输入有效变量名，可用文字、数字和下划线，不能以数字开头';
        }
        if (names.has(name)) {
            return '变量「' + name + '」重复';
        }
        names.add(name);
    }
    const fields = new Set<string>();
    for (const item of bindings) {
        if (!item.label.trim() || !Number.isInteger(item.column) || item.column < 0 ||
            item.column >= columns || !Object.hasOwn(readLabels, item.read)) {
            return '绑定的行、列或读取类型无效';
        }
        const key = item.column + ':' + item.label;
        if (fields.has(key)) {
            return '同一格只能绑定一次';
        }
        fields.add(key);
    }
    return '';
}
