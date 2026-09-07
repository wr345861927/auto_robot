(() => {
  if (window.__autoRobotIpcCheck) return;
  window.__autoRobotIpcCheck = true;
  const invoke = (command, args = {}) => window.__TAURI_INTERNALS__.invoke(command, args);
  (async () => {
    const report = { ok: false, checks: {} };
    const id = `diagnostic-${crypto.randomUUID()}`;
    try {
      const deadline = Date.now() + 30000;
      while (!document.querySelector('.app-shell')) {
        if (Date.now() > deadline) throw new Error('Vue application did not mount');
        await new Promise(resolve => setTimeout(resolve, 50));
      }
      report.checks.vueMounted = true;
      report.checks.navigationPages = document.querySelectorAll('.nav-item').length;
      const initial = await invoke('bootstrap');
      report.checks.seededTasks = initial.tasks.length;
      report.checks.seededAssets = initial.assets.length;
      report.checks.offlineVisionReady = initial.visionReady;
      report.checks.devices = (await invoke('list_devices')).length;
      const image = await invoke('asset_image', { id: initial.assets[0].id });
      report.checks.assetDecoded = image.startsWith('data:image/');
      const task = { schemaVersion: 1, id, name: '诊断任务', description: '原生 IPC 保存验证',
        category: 'general', variables: {}, limits: { maxSteps: 10, maxDurationSecs: 10, maxConsumables: 0 },
        entryNodeId: 'end', nodes: [{ id: 'end', type: 'end', label: '结束', params: {}, position: { x: 0, y: 0 } }], edges: [] };
      await invoke('save_task', { task });
      const saved = await invoke('bootstrap');
      report.checks.saveRead = saved.tasks.some(item => item.id === id && item.name === '诊断任务');
      await invoke('save_schedule', { schedule: { schemaVersion: 1, id, taskId: id,
        deviceSerial: 'diagnostic-never-run', kind: 'interval', intervalMinutes: 60, enabled: false } });
      report.checks.disabledSchedule = (await invoke('bootstrap')).schedules.some(item => item.id === id && !item.enabled);
      await invoke('delete_schedule', { id });
      await invoke('delete_task', { id });
      report.checks.deleteRead = !(await invoke('bootstrap')).tasks.some(item => item.id === id);
      report.ok = report.checks.vueMounted && report.checks.navigationPages === 6
        && report.checks.seededTasks === 15 && report.checks.seededAssets === 29
        && report.checks.offlineVisionReady && report.checks.assetDecoded
        && report.checks.saveRead && report.checks.disabledSchedule && report.checks.deleteRead;
    } catch (error) {
      report.error = String(error);
      try { await invoke('delete_schedule', { id }); await invoke('delete_task', { id }); } catch {}
    }
    await invoke('finish_ipc_check', { report });
  })();
})();
