import { defineConfig } from 'vite';
import vue from '@vitejs/plugin-vue';
export default defineConfig({ plugins: [vue()], clearScreen: false, server: { port: 1420, strictPort: true, watch: { ignored: ['**/.tools/**','**/.venv/**','**/src-tauri/**','**/vision/**','**/resources/vision/**','**/artifacts/**'] } }, envPrefix: ['VITE_', 'TAURI_ENV_*'], build: { target: 'es2022' } });
