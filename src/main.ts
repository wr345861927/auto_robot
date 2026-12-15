import { createApp } from 'vue';
import { createPinia } from 'pinia';
import ElementPlus from 'element-plus';
import zhCn from 'element-plus/es/locale/lang/zh-cn';
import 'element-plus/dist/index.css';
import '@vue-flow/core/dist/style.css';
import '@vue-flow/core/dist/theme-default.css';
import '@vue-flow/controls/dist/style.css';
import '@vue-flow/minimap/dist/style.css';
import './style.css';
import App from './App.vue';

window.addEventListener(
    'contextmenu',
    (event) => {
        event.preventDefault();
    },
    { capture: true },
);

createApp(App).use(createPinia()).use(ElementPlus, { locale: zhCn }).mount('#app');
