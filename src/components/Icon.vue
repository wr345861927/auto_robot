<script setup lang="ts">
withDefaults(defineProps<{ name: string; size?: number }>(), { size: 20 });
const paths: Record<string, string> = {
  screen: 'M5 3h14v14H5z M9 21h6 M12 17v4',
  phone: 'M8 2h8a2 2 0 012 2v16a2 2 0 01-2 2H8a2 2 0 01-2-2V4a2 2 0 012-2z M11 18h2',
  grid: 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z',
  branch: 'M6 3v12a4 4 0 004 4h8 M6 8h8a4 4 0 004-4V3 M3 3h6 M15 3h6 M15 16l3 3-3 3',
  image: 'M3 3h18v18H3z M3 16l5-5 5 5 3-3 5 5 M15 7h.01',
  clock: 'M12 8v5l3 2 M22 12a10 10 0 11-20 0 10 10 0 0120 0',
  settings: 'M12 8a4 4 0 100 8 4 4 0 000-8 M9 2h6l1 4 4 1 2 5-3 3v5l-5 2-3-3-5 1-3-5 2-4-1-5z',
  play: 'M7 4l14 8-14 8z',
  pause: 'M8 4v16 M16 4v16',
  stop: 'M5 5h14v14H5z',
  plus: 'M12 5v14 M5 12h14',
  arrow: 'M5 12h14 M13 6l6 6-6 6',
  chevron: 'M9 5l7 7-7 7',
  refresh: 'M20 8a9 9 0 10.5 7 M20 3v5h-5',
  download: 'M12 3v12 M7 10l5 5 5-5 M4 17v4h16v-4',
  upload: 'M12 16V4 M7 9l5-5 5 5 M4 17v4h16v-4',
  search: 'M21 21l-6-6 M17 10a7 7 0 11-14 0 7 7 0 0114 0',
  folder: 'M3 7V4h6l3 3h9v14H3z',
  check: 'M5 12l4 4L19 6',
  close: 'M6 6l12 12 M6 18L18 6',
  trash: 'M3 6h18 M5 6l1 15h12l1-15 M9 6V3h6v3 M10 10v7 M14 10v7',
  copy: 'M8 8h13v13H8z M16 8V3H3v13h5',
  save: 'M3 3h15l3 3v15H3z M7 3v6h10V3 M7 21v-8h10v8',
  undo: 'M9 4L3 10l6 6 M3 10h11a7 7 0 017 7',
  target: 'M12 2v4 M12 18v4 M2 12h4 M18 12h4 M19 12a7 7 0 11-14 0 7 7 0 0114 0 M12 11v2',
  pointer: 'M4 3l7 18 3-7 7-3z',
  move: 'M12 3v18 M3 12h18 M8 7l4-4 4 4 M8 17l4 4 4-4 M7 8l-4 4 4 4 M17 8l4 4-4 4',
  scan: 'M8 3H3v5 M16 3h5v5 M3 16v5h5 M21 16v5h-5 M7 8h10 M7 12h10 M7 16h6',
  keyboard: 'M2 5h20v14H2z M5 9h1 M9 9h1 M13 9h1 M17 9h1 M6 15h12',
  code: 'M8 6l-6 6 6 6 M16 6l6 6-6 6 M14 3l-4 18',
  repeat: 'M3 7h15l-4-4 M18 7l-4 4 M21 17H6l4-4 M6 17l4 4',
  layers: 'M12 2l10 5-10 5L2 7z M2 12l10 5 10-5 M2 17l10 5 10-5',
  wifi: 'M2 8a16 16 0 0120 0 M5 12a11 11 0 0114 0 M8 16a6 6 0 018 0 M12 20h.01',
  bolt: 'M13 2L3 14h8l-1 8 11-13h-8z',
  info: 'M12 11v6 M12 7h.01 M22 12a10 10 0 11-20 0 10 10 0 0120 0',
  crop: 'M6 2v16h16 M2 6h16v16',
  terminal: 'M4 5l6 7-6 7 M13 19h7',
  calendar: 'M4 5h16v16H4z M4 10h16 M8 2v6 M16 2v6',
  step: 'M5 4l11 8-11 8z M20 4v16',
  eye: 'M2 12s4-8 10-8 10 8 10 8-4 8-10 8S2 12 2 12 M15 12a3 3 0 11-6 0 3 3 0 016 0',
  link: 'M10 14l4-4 M8 16l-2 2a4 4 0 01-6-6l4-4a4 4 0 016 0 M16 8l2-2a4 4 0 016 6l-4 4a4 4 0 01-6 0',
};
</script>
<template>
  <svg
    :width="size"
    :height="size"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="1.7"
    stroke-linecap="round"
    stroke-linejoin="round"
    aria-hidden="true"
  >
    <path :d="paths[name] || paths.grid" />
  </svg>
</template>
