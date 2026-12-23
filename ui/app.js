(() => {
  'use strict';

  const byId = (id) => document.getElementById(id);
  const icon = {
    consoleShell: byId('consoleShell'),
    consoleFrame: byId('consoleFrame'),
    consoleGlyph: byId('consoleGlyph'),
    consoleEndpoint: byId('consoleEndpoint'),
    consoleTitle: byId('consoleTitle'),
    consoleDesc: byId('consoleDesc'),
    consoleProgress: byId('consoleProgress'),
    consoleProgressBar: byId('consoleProgressBar'),
    consolePercent: byId('consolePercent'),
    consoleActions: byId('consoleActions'),
    consolePrimary: byId('consolePrimary'),
    consoleSecondary: byId('consoleSecondary'),
    consoleFootnote: byId('consoleFootnote'),
  };

  const ui = {
    ...icon,
    tabs: Array.from(document.querySelectorAll('.tab')),
    views: Array.from(document.querySelectorAll('.view')),
    statusPill: byId('statusPill'),
    statusText: byId('statusText'),
    headingServiceText: byId('headingServiceText'),
    configSavedBadge: byId('configSavedBadge'),
    rootInput: byId('rootInput'),
    modelSelect: byId('modelSelect'),
    refreshModelsButton: byId('refreshModelsButton'),
    pickRootButton: byId('pickRootButton'),
    modelHint: byId('modelHint'),
    contextInput: byId('contextInput'),
    contextChoices: byId('contextChoices'),
    kvSelect: byId('kvSelect'),
    portInput: byId('portInput'),
    extraInput: byId('extraInput'),
    specInput: byId('specInput'),
    kvResidentInput: byId('kvResidentInput'),
    vramReserveMibInput: byId('vramReserveMibInput'),
    ramReserveMibInput: byId('ramReserveMibInput'),
    configForm: byId('configForm'),
    saveConfigButton: byId('saveConfigButton'),
    configPathHint: byId('configPathHint'),
    formStart: byId('formStart'),
    formStop: byId('formStop'),
    doctorButton: byId('doctorButton'),
    doctorSummary: byId('doctorSummary'),
    commandPreview: byId('commandPreview'),
    copyCommandButton: byId('copyCommandButton'),
    openBrowserButton: byId('openBrowserButton'),
    openLogButton: byId('openLogButton'),
    openEngineDirButton: byId('openEngineDirButton'),
    autoScrollToggle: byId('autoScrollToggle'),
    logsOpenLogButton: byId('logsOpenLogButton'),
    logsOpenEngineDirButton: byId('logsOpenEngineDirButton'),
    launcherLog: byId('launcherLog'),
    launcherLogCount: byId('launcherLogCount'),
    serviceLog: byId('serviceLog'),
    serviceLogPath: byId('serviceLogPath'),
    monitorLive: byId('monitorLive'),
    monitorUpdated: byId('monitorUpdated'),
    gpuCards: byId('gpuCards'),
    gpuEmpty: byId('gpuEmpty'),
    gpuEmptyTitle: byId('gpuEmptyTitle'),
    gpuEmptyDesc: byId('gpuEmptyDesc'),
    cpuModel: byId('cpuModel'),
    cpuCores: byId('cpuCores'),
    cpuUsage: byId('cpuUsage'),
    cpuSpark: byId('cpuSpark'),
    cpuSamples: byId('cpuSamples'),
    memoryBadge: byId('memoryBadge'),
    memoryUsage: byId('memoryUsage'),
    memorySpark: byId('memorySpark'),
    memoryProgress: byId('memoryProgress'),
    memoryUsed: byId('memoryUsed'),
    memoryAvailable: byId('memoryAvailable'),
    diskPath: byId('diskPath'),
    diskBadge: byId('diskBadge'),
    diskUsage: byId('diskUsage'),
    diskUsed: byId('diskUsed'),
    diskProgress: byId('diskProgress'),
    diskFree: byId('diskFree'),
    diskTotal: byId('diskTotal'),
    systemCpu: byId('systemCpu'),
    systemCores: byId('systemCores'),
    systemMemory: byId('systemMemory'),
    systemUptime: byId('systemUptime'),
    systemGpuSource: byId('systemGpuSource'),
    updateCard: byId('updateCard'),
    updateBadge: byId('updateBadge'),
    updateCurrent: byId('updateCurrent'),
    updateCurrentNote: byId('updateCurrentNote'),
    updateLatest: byId('updateLatest'),
    updateLatestNote: byId('updateLatestNote'),
    checkUpdateButton: byId('checkUpdateButton'),
    installUpdateButton: byId('installUpdateButton'),
    updateProgressRow: byId('updateProgressRow'),
    updateProgress: byId('updateProgress'),
    updateProgressText: byId('updateProgressText'),
    updateProxyInput: byId('updateProxyInput'),
    updateMessage: byId('updateMessage'),
    updateReleaseLink: byId('updateReleaseLink'),
    footerDot: byId('footerDot'),
    footerEndpoint: byId('footerEndpoint'),
    footerModel: byId('footerModel'),
    footerVersion: byId('footerVersion'),
    toastStack: byId('toastStack'),
    modalBackdrop: byId('modalBackdrop'),
    modalBadge: byId('modalBadge'),
    modalTitle: byId('modalTitle'),
    modalMessage: byId('modalMessage'),
    modalCancel: byId('modalCancel'),
    modalConfirm: byId('modalConfirm'),
    headingBadge: document.querySelector('.heading-badge'),
  };

  const state = {
    snapshot: null,
    bootstrapped: false,
    queuedState: null,
    pending: new Map(),
    requestId: 0,
    formHydrated: false,
    modelsSignature: '',
    iframeTarget: null,
    iframeLoaded: false,
    lastRenderedHealthState: null,
    operation: null,
    updateAction: null,
    stopCooldownUntil: 0,
    autoSaveTimer: null,
    saveInFlight: false,
    saveQueued: false,
    saveNotify: false,
    badgeTimer: null,
    previewTimer: null,
    previewSeq: 0,
    lastLauncherText: null,
    lastServiceText: null,
    monitorHistory: { cpu: [], memory: [], gpu: new Map(), lastSampleMs: 0 },
    gpuView: { signature: '', cards: [] },
    modal: null,
  };

  const HISTORY_LIMIT = 72;

  function basename(path) {
    const parts = String(path || '').split(/[\\/]/).filter(Boolean);
    return parts.length ? parts[parts.length - 1] : '';
  }

  function formatDuration(milliseconds) {
    if (!Number.isFinite(milliseconds)) {
      return '';
    }
    if (milliseconds < 1000) {
      return `${Math.round(milliseconds)} ms`;
    }
    return `${(milliseconds / 1000).toFixed(1)} s`;
  }

  function clampPercent(value) {
    return Math.max(0, Math.min(100, Number(value)));
  }

  function formatBytes(bytes) {
    const value = Number(bytes);
    if (!Number.isFinite(value) || value <= 0) {
      return '--';
    }
    if (value >= 1024 ** 3) {
      return `${(value / 1024 ** 3).toFixed(1)} GB`;
    }
    if (value >= 1024 ** 2) {
      return `${(value / 1024 ** 2).toFixed(0)} MB`;
    }
    if (value >= 1024) {
      return `${(value / 1024).toFixed(0)} KB`;
    }
    return `${Math.round(value)} B`;
  }

  function formatMiB(mib) {
    const value = Number(mib);
    if (!Number.isFinite(value) || value <= 0) {
      return '--';
    }
    if (value >= 1024) {
      return `${(value / 1024).toFixed(1)} GB`;
    }
    return `${Math.round(value)} MB`;
  }

  function formatPercentValue(value) {
    const number = Number(value);
    return Number.isFinite(number) ? String(Math.round(clampPercent(number))) : '--';
  }

  function formatClock(timestamp) {
    const date = new Date(Number(timestamp));
    if (!Number.isFinite(date.getTime())) {
      return '--:--:--';
    }
    return date.toLocaleTimeString('zh-CN', { hour12: false });
  }

  function formatUptime(seconds) {
    const value = Number(seconds);
    if (!Number.isFinite(value) || value < 0) {
      return '--';
    }
    const days = Math.floor(value / 86400);
    const hours = Math.floor((value % 86400) / 3600);
    const minutes = Math.floor((value % 3600) / 60);
    if (days > 0) {
      return `${days} 天 ${hours} 小时`;
    }
    if (hours > 0) {
      return `${hours} 小时 ${minutes} 分钟`;
    }
    return `${minutes} 分钟`;
  }

  function recordTelemetry(telemetry) {
    if (!telemetry) {
      return;
    }
    const sampleMs = Number(telemetry.sampledAtMs);
    if (!Number.isFinite(sampleMs) || sampleMs <= 0) {
      return;
    }
    const history = state.monitorHistory;
    if (sampleMs === history.lastSampleMs) {
      return;
    }
    if (sampleMs < history.lastSampleMs) {
      history.cpu.length = 0;
      history.memory.length = 0;
      history.gpu.clear();
    }
    history.lastSampleMs = sampleMs;

    const cpu = telemetry.cpu && Number.isFinite(telemetry.cpu.usagePercent)
      ? clampPercent(telemetry.cpu.usagePercent)
      : 0;
    const memory = telemetry.memory && Number.isFinite(telemetry.memory.usagePercent)
      ? clampPercent(telemetry.memory.usagePercent)
      : 0;
    history.cpu.push(cpu);
    history.memory.push(memory);
    while (history.cpu.length > HISTORY_LIMIT) {
      history.cpu.shift();
    }
    while (history.memory.length > HISTORY_LIMIT) {
      history.memory.shift();
    }

    const currentGpuIndices = new Set();
    for (const gpu of Array.isArray(telemetry.gpus) ? telemetry.gpus : []) {
      const key = Number(gpu.index);
      if (!Number.isFinite(key)) {
        continue;
      }
      currentGpuIndices.add(key);
      const values = history.gpu.get(key) || [];
      values.push(clampPercent(gpu.utilizationPercent));
      while (values.length > HISTORY_LIMIT) {
        values.shift();
      }
      history.gpu.set(key, values);
    }
    for (const key of Array.from(history.gpu.keys())) {
      if (!currentGpuIndices.has(key)) {
        history.gpu.delete(key);
      }
    }
  }

  function updateSparkline(svg, values) {
    if (!svg) {
      return;
    }
    const line = svg.querySelector('.spark-line');
    const area = svg.querySelector('.spark-area');
    const list = (Array.isArray(values) ? values : []).map((value) => (
      Number.isFinite(Number(value)) ? clampPercent(value) : 0
    ));
    if (!list.length) {
      line.setAttribute('points', '');
      area.setAttribute('points', '');
      return;
    }
    const width = 240;
    const height = 58;
    const top = 4;
    const bottom = height - 4;
    const display = list.length === 1 ? [list[0], list[0]] : list;
    const points = display.map((value, index) => {
      const x = (index / (display.length - 1)) * width;
      const y = bottom - (value / 100) * (bottom - top);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    }).join(' ');
    line.setAttribute('points', points);
    area.setAttribute('points', `0,${height} ${points} ${width},${height}`);
  }

  function rpc(action, payload = {}) {
    return new Promise((resolve, reject) => {
      const id = ++state.requestId;
      const timeoutMs = action === 'install_basalt_update'
        ? 2700000
        : action === 'run_doctor'
          ? 195000
          : action === 'check_basalt_update'
            ? 90000
            : 30000;
      const timeout = window.setTimeout(() => {
        if (state.pending.delete(id)) {
          reject(new Error(`操作超时：${action}`));
        }
      }, timeoutMs);
      state.pending.set(id, { resolve, reject, timeout });
      try {
        window.ipc.postMessage(JSON.stringify({ id, action, payload }));
      } catch (error) {
        window.clearTimeout(timeout);
        state.pending.delete(id);
        reject(error);
      }
    });
  }

  function handleReply(message) {
    const job = state.pending.get(message.id);
    if (!job) {
      return;
    }
    window.clearTimeout(job.timeout);
    state.pending.delete(message.id);
    if (message.ok) {
      job.resolve(message.data || {});
      return;
    }
    const error = new Error(message.error || '操作失败');
    error.code = message.code || 'error';
    error.data = message.data;
    job.reject(error);
  }

  function receive(message) {
    if (!message || typeof message !== 'object') {
      return;
    }
    if (message.type === 'reply') {
      handleReply(message);
      return;
    }
    if (message.type === 'state') {
      if (!state.bootstrapped) {
        state.queuedState = message.data;
        return;
      }
      applySnapshot(message.data);
    }
  }

  window.__basalt = { receive };

  function describeService(snapshot) {
    const health = snapshot.health || { state: 'offline' };
    if (health.state === 'ready') {
      return { tone: 'ok', label: '服务运行中', overlay: 'console-ready', online: true };
    }
    if (health.state === 'loading') {
      const percent = Number.isFinite(health.percent) ? ` ${Math.round(health.percent)}%` : '';
      return { tone: 'warn', label: `模型加载中${percent}`, overlay: 'loading', online: true };
    }
    if (snapshot.managed) {
      return { tone: 'warn', label: '正在启动', overlay: 'starting', online: false };
    }
    if (health.state === 'other') {
      return { tone: 'bad', label: '端口被占用', overlay: 'other', online: false };
    }
    if (health.tcpOpen) {
      return { tone: 'warn', label: '端口被占用', overlay: 'occupied', online: false };
    }
    if (snapshot.lastExit) {
      return { tone: 'bad', label: '服务已退出', overlay: 'exited', online: false };
    }
    return { tone: 'idle', label: '服务未运行', overlay: 'offline', online: false };
  }

  function setBadge(text, className) {
    ui.configSavedBadge.textContent = text;
    ui.configSavedBadge.classList.remove('is-saving', 'is-saved', 'is-error');
    if (className) {
      ui.configSavedBadge.classList.add(className);
    }
  }

  function populateChoices(snapshot) {
    ui.contextChoices.replaceChildren();
    for (const value of snapshot.contextChoices || []) {
      const option = document.createElement('option');
      option.value = value;
      ui.contextChoices.append(option);
    }

    const kvValues = Array.from(snapshot.kvChoices || []);
    if (snapshot.config.kv && !kvValues.includes(snapshot.config.kv)) {
      kvValues.push(snapshot.config.kv);
    }
    ui.kvSelect.replaceChildren();
    for (const value of kvValues) {
      const option = document.createElement('option');
      option.value = value;
      option.textContent = value;
      ui.kvSelect.append(option);
    }
  }

  function ensureKvOption(value) {
    if (!value) {
      if (!Array.from(ui.kvSelect.options).some((option) => option.value === '')) {
        const option = document.createElement('option');
        option.value = '';
        option.textContent = '选择 KV 精度…';
        ui.kvSelect.prepend(option);
      }
      return;
    }
    if (!Array.from(ui.kvSelect.options).some((option) => option.value === value)) {
      const option = document.createElement('option');
      option.value = value;
      option.textContent = value;
      ui.kvSelect.append(option);
    }
  }

  function syncModels(models, selected) {
    const list = Array.from(models || []);
    const wanted = selected || '';
    const signature = JSON.stringify(list);
    const selectionPresent = Array.from(ui.modelSelect.options).some((option) => option.value === wanted);
    if (signature !== state.modelsSignature || !selectionPresent || ui.modelSelect.options.length === 0) {
      ui.modelSelect.replaceChildren();
      if (wanted && !list.includes(wanted)) {
        const current = document.createElement('option');
        current.value = wanted;
        current.textContent = `${basename(wanted)}（当前）`;
        current.title = wanted;
        ui.modelSelect.append(current);
      }
      if (list.length === 0 && !wanted) {
        const placeholder = document.createElement('option');
        placeholder.value = '';
        placeholder.textContent = '未找到 .basalt 模型';
        ui.modelSelect.append(placeholder);
      }
      for (const path of list) {
        const option = document.createElement('option');
        option.value = path;
        option.textContent = basename(path);
        option.title = path;
        ui.modelSelect.append(option);
      }
      state.modelsSignature = signature;
    }
    const nextValue = list.includes(wanted) || wanted ? wanted : (list[0] || '');
    if (ui.modelSelect.value !== nextValue) {
      ui.modelSelect.value = nextValue;
    }
    ui.modelSelect.title = ui.modelSelect.value || '';
    ui.modelHint.textContent = list.length
      ? `找到 ${list.length} 个 .basalt 模型，按文件名排序。`
      : '当前目录的 models 文件夹中没有 .basalt 模型。';
  }

  function hydrateForm(config) {
    ui.rootInput.value = config.root || '';
    hydrateChoicesFor(config);
    ui.contextInput.value = config.context || '';
    ui.portInput.value = config.port || '';
    ui.extraInput.value = config.extra || '';
    ui.specInput.value = config.spec || '';
    ui.kvResidentInput.value = config.kvResident || '';
    ui.vramReserveMibInput.value = config.vramReserveMib || '';
    ui.ramReserveMibInput.value = config.ramReserveMib || '';
    ui.updateProxyInput.value = config.updateProxy || '';
    const snapshot = state.snapshot;
    syncModels(snapshot ? snapshot.models : [], config.model || '');
  }

  function hydrateChoicesFor(config) {
    ensureKvOption(config.kv || '');
    if (Array.from(ui.kvSelect.options).some((option) => option.value === (config.kv || ''))) {
      ui.kvSelect.value = config.kv || '';
    } else {
      ui.kvSelect.value = '';
    }
  }

  function readFormConfig() {
    return {
      root: ui.rootInput.value.trim(),
      model: ui.modelSelect.value.trim(),
      context: ui.contextInput.value.trim(),
      kv: ui.kvSelect.value.trim(),
      extra: ui.extraInput.value.trim(),
      spec: ui.specInput.value.trim(),
      kvResident: ui.kvResidentInput.value.trim(),
      vramReserveMib: ui.vramReserveMibInput.value.trim(),
      ramReserveMib: ui.ramReserveMibInput.value.trim(),
      port: ui.portInput.value.trim(),
      updateProxy: ui.updateProxyInput.value.trim(),
    };
  }

  function applyHydration(snapshot) {
    if (!snapshot) {
      return;
    }
    state.snapshot = snapshot;
    if (!state.formHydrated) {
      populateChoices(snapshot);
    }
    hydrateForm(snapshot.config);
    state.formHydrated = true;
    state.lastRenderedHealthState = snapshot.health ? snapshot.health.state : null;
    clearTimeout(state.badgeTimer);
    setBadge('更改会自动保存', '');
    applyStaticSnapshotFields(snapshot);
    render();
    schedulePreview(0);
  }

  function applySnapshot(snapshot) {
    if (!snapshot) {
      return;
    }
    state.snapshot = snapshot;
    if (!state.formHydrated) {
      populateChoices(snapshot);
      hydrateForm(snapshot.config);
      state.formHydrated = true;
      setBadge('更改会自动保存', '');
    } else {
      syncModels(snapshot.models, ui.modelSelect.value || snapshot.config.model);
    }
    applyStaticSnapshotFields(snapshot);
    render();
  }

  function applyStaticSnapshotFields(snapshot) {
    ui.configPathHint.textContent = `配置文件：${snapshot.configPath}`;
    ui.configPathHint.title = snapshot.configPath;
    ui.serviceLogPath.textContent = snapshot.serviceLogPath;
    ui.serviceLogPath.title = snapshot.serviceLogPath;
    ui.footerVersion.textContent = `Rust 启动器 · v${snapshot.appVersion}`;
    ui.footerEndpoint.textContent = snapshot.health && snapshot.health.url
      ? snapshot.health.url
      : `http://127.0.0.1:${snapshot.config.port || '8080'}/`;
    ui.footerModel.textContent = basename(snapshot.config.model) || '未选择模型';
    ui.footerModel.title = snapshot.config.model || '';
  }

  function busyForActions() {
    const snapshot = state.snapshot;
    return state.operation || (snapshot && snapshot.busy) || (state.updateAction ? 'update' : null) || null;
  }

  function isBusyLabel(value) {
    return value === 'start' || value === 'stop' || value === 'doctor' || value === 'dialog' || value === 'update';
  }

  function render() {
    const snapshot = state.snapshot;
    if (!snapshot) {
      return;
    }
    const service = describeService(snapshot);
    renderStatus(snapshot, service);
    renderActions(snapshot, service);
    renderConsole(snapshot, service);
    renderDoctor(snapshot);
    renderLogs(snapshot);
    recordTelemetry(snapshot.telemetry);
    renderMonitor(snapshot);
    renderUpdate(snapshot, service);
    ui.footerDot.dataset.tone = service.tone;
  }

  function renderStatus(snapshot, service) {
    ui.statusPill.dataset.tone = service.tone;
    ui.statusText.textContent = service.label;
    if (ui.headingBadge) {
      ui.headingBadge.dataset.tone = service.tone;
    }
    ui.headingServiceText.textContent = service.label;
  }

  function renderActions(snapshot, service) {
    const busy = busyForActions();
    const blocked = !!busy && isBusyLabel(busy);
    const coolingDown = Date.now() < state.stopCooldownUntil;
    const showStop = service.online || snapshot.managed;
    ui.formStop.hidden = !showStop;
    ui.formStart.hidden = showStop;
    ui.formStart.disabled = blocked || service.online || snapshot.managed;
    ui.formStop.disabled = blocked || coolingDown || !showStop;
    const doctorRunning = state.operation === 'doctor' || snapshot.busy === 'doctor';
    ui.doctorButton.disabled = blocked;
    ui.doctorButton.classList.toggle('is-busy', doctorRunning);
    ui.doctorButton.textContent = doctorRunning
      ? '正在检查环境…'
      : '环境 / GPU 检查（doctor）';
    ui.pickRootButton.disabled = blocked;
    ui.refreshModelsButton.disabled = blocked;
  }

  function renderDoctor(snapshot) {
    const doctor = snapshot.lastDoctor;
    if (!doctor) {
      ui.doctorSummary.hidden = true;
      ui.doctorSummary.replaceChildren();
      return;
    }
    ui.doctorSummary.hidden = false;
    ui.doctorSummary.classList.remove('is-success', 'is-failure', 'is-timeout');
    let label;
    let className;
    if (doctor.timedOut) {
      label = 'doctor 执行超时';
      className = 'is-timeout';
    } else if (doctor.success) {
      label = 'doctor 检查通过';
      className = 'is-success';
    } else {
      label = 'doctor 发现需要注意的问题';
      className = 'is-failure';
    }
    ui.doctorSummary.classList.add(className);
    const parts = [label];
    const duration = formatDuration(doctor.durationMs);
    if (duration) {
      parts.push(duration);
    }
    if (doctor.exitCode !== null && doctor.exitCode !== undefined) {
      parts.push(`退出码 ${doctor.exitCode}`);
    }
    ui.doctorSummary.textContent = parts.join(' · ');
    ui.doctorSummary.title = doctor.output || '';
  }

  function renderConsole(snapshot, service) {
    const health = snapshot.health || { state: 'offline' };
    const port = snapshot.config.port || '8080';
    const readyUrl = health.url || `http://127.0.0.1:${port}/`;
    ui.consoleEndpoint.textContent = `127.0.0.1:${port}`;

    if (health.state === 'ready') {
      const newlyReady = state.lastRenderedHealthState !== 'ready';
      if (state.iframeTarget !== readyUrl || newlyReady) {
        state.iframeTarget = readyUrl;
        state.iframeLoaded = false;
        ui.consoleShell.classList.remove('is-live');
        ui.consoleFrame.src = readyUrl;
      }
      if (state.iframeLoaded && state.iframeTarget === readyUrl) {
        ui.consoleShell.classList.add('is-live');
      } else {
        ui.consoleShell.classList.remove('is-live');
      }
    } else {
      state.iframeLoaded = false;
      ui.consoleShell.classList.remove('is-live');
    }
    state.lastRenderedHealthState = health.state;

    let title;
    let description;
    let primaryLabel = null;
    let primaryAction = null;
    let secondaryLabel = null;
    let secondaryAction = null;
    let showProgress = false;
    let percent = null;
    let footnote = '';
    let glyphState = 'error';
    const goLauncher = () => switchTab('launcher');
    const goLogs = () => switchTab('logs');

    switch (service.overlay) {
      case 'console-ready':
        glyphState = 'loading';
        title = '控制台已就绪';
        description = `正在载入 ${readyUrl} 的 Basalt 控制台…`;
        footnote = '若页面长时间没有出现，请切到“日志”查看服务输出。';
        break;
      case 'loading':
        glyphState = 'loading';
        title = '模型正在加载';
        description = health.detail
          ? `模型正在准备中：${health.detail}。就绪后控制台会自动出现在这里。`
          : 'Basalt 已响应，正在准备模型权重。就绪后 8080 控制台会自动出现在这里。';
        primaryLabel = '打开启动设置';
        primaryAction = goLauncher;
        secondaryLabel = '查看日志';
        secondaryAction = goLogs;
        showProgress = true;
        percent = Number.isFinite(health.percent) ? clampPercent(health.percent) : null;
        footnote = [
          health.model ? `模型：${health.model}` : null,
          `端口 ${port}`,
        ].filter(Boolean).join(' · ');
        break;
      case 'starting':
        glyphState = 'loading';
        title = '正在启动 Basalt';
        description = '服务进程已创建，正在等待本机端口响应。模型加载可能需要一些时间，就绪后控制台会自动嵌入。';
        primaryLabel = '打开启动设置';
        primaryAction = goLauncher;
        secondaryLabel = '查看日志';
        secondaryAction = goLogs;
        showProgress = true;
        percent = null;
        footnote = `PID ${snapshot.managedPid || '-'} · 端口 ${port}`;
        break;
      case 'offline':
        glyphState = 'offline';
        title = '本地控制台尚未启动';
        description = '启动 Basalt 服务后，8080 控制台会直接嵌入这个窗口。先确认模型文件与启动参数，再开始。';
        primaryLabel = '打开启动设置';
        primaryAction = goLauncher;
        secondaryLabel = '查看日志';
        secondaryAction = goLogs;
        footnote = snapshot.config.model
          ? `当前模型：${basename(snapshot.config.model)}`
          : '还没有选择模型文件，请先在启动设置中配置。';
        break;
      case 'exited':
        glyphState = 'error';
        {
          const code = snapshot.lastExit && snapshot.lastExit.code !== null && snapshot.lastExit.code !== undefined
            ? snapshot.lastExit.code
            : '-';
          title = '服务已退出';
          description = `启动进程已退出（退出码 ${code}）。查看服务输出或先运行 doctor 预检，定位原因后再重新启动。`;
          primaryLabel = '查看日志';
          primaryAction = goLogs;
          secondaryLabel = '打开启动设置';
          secondaryAction = goLauncher;
          footnote = snapshot.lastExit && snapshot.lastExit.pid
            ? `上次 PID ${snapshot.lastExit.pid}`
            : '';
        }
        break;
      case 'other':
        glyphState = 'error';
        title = `端口 ${port} 已被其他 HTTP 服务占用`;
        description = `127.0.0.1:${port}/health 返回的不是 Basalt 响应。请打开启动设置检查占用，或确认它是转发到 Basalt 的代理。`;
        primaryLabel = '打开启动设置';
        primaryAction = goLauncher;
        secondaryLabel = '查看日志';
        secondaryAction = goLogs;
        footnote = health.detail ? `响应摘要：${health.detail}` : '';
        break;
      case 'occupied':
        glyphState = 'error';
        title = `端口 ${port} 已被占用`;
        description = health.detail
          ? `端口可以连接，但没有可识别的 Basalt 健康响应：${health.detail}`
          : '端口已被监听，但没有拿到 Basalt 健康响应。可以打开启动设置确认占用程序。';
        primaryLabel = '打开启动设置';
        primaryAction = goLauncher;
        secondaryLabel = '查看日志';
        secondaryAction = goLogs;
        footnote = '';
        break;
      default:
        glyphState = 'error';
        title = '正在连接本地服务…';
        description = '正在读取配置并检查本地 Basalt 服务。';
        break;
    }

    ui.consoleGlyph.dataset.state = glyphState;
    ui.consoleTitle.textContent = title;
    ui.consoleDesc.textContent = description;
    ui.consoleFootnote.textContent = footnote;

    ui.consoleActions.hidden = false;
    ui.consolePrimary.hidden = !primaryLabel;
    ui.consolePrimary.textContent = primaryLabel || '';
    ui.consolePrimary.onclick = primaryAction;
    ui.consoleSecondary.hidden = !secondaryLabel;
    ui.consoleSecondary.textContent = secondaryLabel || '';
    ui.consoleSecondary.onclick = secondaryAction;
    if (!primaryLabel && !secondaryLabel) {
      ui.consoleActions.hidden = true;
    }

    ui.consoleProgress.hidden = !showProgress;
    ui.consoleProgress.classList.toggle('is-indeterminate', showProgress && percent === null);
    if (showProgress) {
      if (percent === null) {
        ui.consoleProgressBar.removeAttribute('value');
        ui.consolePercent.textContent = '等待中';
      } else {
        ui.consoleProgressBar.value = percent;
        ui.consolePercent.textContent = `${Math.round(percent)}%`;
      }
    } else {
      ui.consoleProgressBar.value = 0;
      ui.consolePercent.textContent = '';
    }
  }

  function updateLogPre(element, text) {
    const stick = ui.autoScrollToggle.checked
      || element.scrollHeight - element.scrollTop - element.clientHeight < 48;
    element.textContent = text;
    if (stick) {
      element.scrollTop = element.scrollHeight;
    }
  }

  function renderLogs(snapshot) {
    const lines = Array.isArray(snapshot.launcherLog) ? snapshot.launcherLog : [];
    const launcherText = lines.join('\n');
    if (launcherText !== state.lastLauncherText) {
      updateLogPre(ui.launcherLog, launcherText || '暂无启动器日志。');
      state.lastLauncherText = launcherText;
      ui.launcherLogCount.textContent = `${lines.length} 行`;
    }
    const serviceText = snapshot.serviceLogTail && snapshot.serviceLogTail.trim()
      ? snapshot.serviceLogTail
      : '服务尚未输出日志。';
    if (serviceText !== state.lastServiceText) {
      updateLogPre(ui.serviceLog, serviceText);
      state.lastServiceText = serviceText;
    }
  }

  function createGpuCard(gpu) {
    const card = document.createElement('article');
    card.className = 'card gpu-card';
    card.innerHTML = [
      '<div class="gpu-head">',
      '<div class="gpu-identity"><div class="gpu-kicker"></div><h2 class="gpu-name"></h2></div>',
      '<div class="gpu-temp"><div class="gpu-temp-line"><span class="gpu-temp-value"></span><span class="gpu-temp-unit">°C</span></div><span class="gpu-temp-label">核心温度</span></div>',
      '</div>',
      '<div class="gpu-util">',
      '<div class="gpu-util-main"><div class="gpu-util-value"><span class="gpu-util-number"></span><span class="gpu-util-unit">%</span></div><div class="gpu-util-label">GPU 利用率</div></div>',
      '<svg class="sparkline gpu" viewBox="0 0 240 58" preserveAspectRatio="none" aria-hidden="true"><polygon class="spark-area"></polygon><polyline class="spark-line"></polyline></svg>',
      '</div>',
      '<div class="gpu-memory"><div class="bar-head"><span>显存</span><span class="gpu-memory-text"></span></div><progress class="gpu-memory-bar" max="100" value="0" aria-label="GPU 显存使用率"></progress></div>',
      '<div class="gpu-stats">',
      '<div class="gpu-stat"><span>显存利用率</span><strong class="gpu-mem-util"></strong></div>',
      '<div class="gpu-stat"><span>功耗</span><strong class="gpu-power"></strong><small class="gpu-power-limit"></small></div>',
      '<div class="gpu-stat"><span>风扇</span><strong class="gpu-fan"></strong><small>转速百分比</small></div>',
      '</div>',
    ].join('');
    const refs = {
      kicker: card.querySelector('.gpu-kicker'),
      name: card.querySelector('.gpu-name'),
      temp: card.querySelector('.gpu-temp-value'),
      util: card.querySelector('.gpu-util-number'),
      spark: card.querySelector('.sparkline.gpu'),
      memoryText: card.querySelector('.gpu-memory-text'),
      memoryBar: card.querySelector('.gpu-memory-bar'),
      memoryUtil: card.querySelector('.gpu-mem-util'),
      power: card.querySelector('.gpu-power'),
      powerLimit: card.querySelector('.gpu-power-limit'),
      fan: card.querySelector('.gpu-fan'),
    };
    refs.kicker.textContent = `NVIDIA GPU #${gpu.index}`;
    refs.name.textContent = gpu.name || 'NVIDIA GPU';
    ui.gpuCards.append(card);
    return refs;
  }

  function updateGpuCard(refs, gpu, history) {
    const optional = (value) => value !== null && value !== undefined && Number.isFinite(Number(value));
    refs.util.textContent = String(Math.round(clampPercent(
      optional(gpu.utilizationPercent) ? gpu.utilizationPercent : 0
    )));
    refs.temp.textContent = optional(gpu.temperatureC)
      ? String(Math.round(Number(gpu.temperatureC)))
      : '--';
    updateSparkline(refs.spark, history);

    const used = Number(gpu.memoryUsedMib);
    const total = Number(gpu.memoryTotalMib);
    const memoryPercent = Number.isFinite(used) && Number.isFinite(total) && total > 0
      ? clampPercent((used / total) * 100)
      : 0;
    refs.memoryText.textContent = `${formatMiB(used)} / ${formatMiB(total)}`;
    refs.memoryBar.value = memoryPercent;
    refs.memoryUtil.textContent = optional(gpu.memoryUtilizationPercent)
      ? `${Math.round(clampPercent(gpu.memoryUtilizationPercent))}%`
      : '--';
    refs.power.textContent = optional(gpu.powerWatts)
      ? `${Number(gpu.powerWatts).toFixed(1)} W`
      : '--';
    refs.powerLimit.textContent = optional(gpu.powerLimitWatts)
      ? `上限 ${Math.round(Number(gpu.powerLimitWatts))} W`
      : '上限 --';
    refs.fan.textContent = optional(gpu.fanPercent)
      ? `${Math.round(clampPercent(gpu.fanPercent))}%`
      : '--';
  }

  function renderMonitor(snapshot) {
    const telemetry = snapshot.telemetry;
    if (!telemetry) {
      ui.monitorLive.dataset.state = 'waiting';
      ui.monitorUpdated.textContent = '等待首次采样…';
      ui.gpuEmpty.hidden = false;
      ui.gpuEmptyTitle.textContent = '正在采集 GPU 指标…';
      ui.gpuEmptyDesc.textContent = 'GPU 使用率、显存、温度和功耗会在首次采样后显示。';
      if (state.gpuView.signature !== '') {
        ui.gpuCards.replaceChildren();
        state.gpuView.signature = '';
        state.gpuView.cards = [];
      }
      return;
    }

    const history = state.monitorHistory;
    const cpu = telemetry.cpu || {};
    const memory = telemetry.memory || {};
    const gpus = Array.isArray(telemetry.gpus) ? telemetry.gpus : [];
    ui.monitorLive.dataset.state = 'live';
    ui.monitorUpdated.textContent = `更新于 ${formatClock(telemetry.sampledAtMs)}`;

    ui.cpuModel.textContent = cpu.model || '未知处理器';
    ui.cpuModel.title = cpu.model || '';
    ui.cpuCores.textContent = Number(cpu.logicalCores) > 0
      ? `${Number(cpu.logicalCores)} 逻辑核`
      : '-- 逻辑核';
    ui.cpuUsage.textContent = formatPercentValue(cpu.usagePercent);
    updateSparkline(ui.cpuSpark, history.cpu);
    ui.cpuSamples.textContent = String(history.cpu.length);

    ui.memoryUsage.textContent = formatPercentValue(memory.usagePercent);
    ui.memoryBadge.textContent = `总 ${formatBytes(memory.totalBytes)}`;
    ui.memoryProgress.value = Number.isFinite(memory.usagePercent)
      ? clampPercent(memory.usagePercent)
      : 0;
    updateSparkline(ui.memorySpark, history.memory);
    ui.memoryUsed.textContent = `已用 ${formatBytes(memory.usedBytes)} / ${formatBytes(memory.totalBytes)}`;
    ui.memoryAvailable.textContent = `可用 ${formatBytes(memory.availableBytes)}`;

    const disk = telemetry.disk;
    if (disk) {
      ui.diskPath.textContent = disk.path || 'Basalt 所在磁盘';
      ui.diskPath.title = disk.path || '';
      ui.diskBadge.textContent = `容量 ${formatBytes(disk.totalBytes)}`;
      ui.diskUsage.textContent = formatPercentValue(disk.usagePercent);
      ui.diskUsed.textContent = `已用 ${formatBytes(disk.usedBytes)}`;
      ui.diskProgress.value = clampPercent(disk.usagePercent);
      ui.diskFree.textContent = `可用 ${formatBytes(disk.freeBytes)}`;
      ui.diskTotal.textContent = `总计 ${formatBytes(disk.totalBytes)}`;
    } else {
      ui.diskPath.textContent = '未获取到磁盘信息';
      ui.diskPath.title = '';
      ui.diskBadge.textContent = '--';
      ui.diskUsage.textContent = '--';
      ui.diskUsed.textContent = '已用 --';
      ui.diskProgress.value = 0;
      ui.diskFree.textContent = '可用 --';
      ui.diskTotal.textContent = '总计 --';
    }

    ui.systemCpu.textContent = cpu.model || '--';
    ui.systemCpu.title = cpu.model || '';
    ui.systemCores.textContent = Number(cpu.logicalCores) > 0
      ? `${Number(cpu.logicalCores)} 个`
      : '--';
    ui.systemMemory.textContent = formatBytes(memory.totalBytes);
    ui.systemUptime.textContent = formatUptime(telemetry.uptimeSeconds);
    ui.systemGpuSource.textContent = gpus.length > 0
      ? `nvidia-smi（${gpus.length} 张 NVIDIA GPU）`
      : 'nvidia-smi 不可用';
    ui.systemGpuSource.title = gpus.length > 0 ? '' : (telemetry.gpuError || '');

    const signature = gpus.map((gpu) => `${gpu.index}:${gpu.name || ''}`).join('|');
    if (signature !== state.gpuView.signature) {
      ui.gpuCards.replaceChildren();
      state.gpuView.cards = gpus.map(createGpuCard);
      state.gpuView.signature = signature;
    }
    ui.gpuEmpty.hidden = gpus.length > 0;
    if (!gpus.length) {
      ui.gpuEmptyTitle.textContent = telemetry.gpuError ? 'GPU 指标不可用' : '没有 GPU 指标';
      ui.gpuEmptyDesc.textContent = telemetry.gpuError || 'GPU 指标会在下一次采样后出现。';
    } else {
      gpus.forEach((gpu, index) => {
        updateGpuCard(state.gpuView.cards[index], gpu, history.gpu.get(Number(gpu.index)) || []);
      });
    }
  }

  function formatReleaseDate(value) {
    if (!value) {
      return '';
    }
    const date = new Date(value);
    return Number.isFinite(date.getTime())
      ? date.toLocaleDateString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit' })
      : '';
  }

  function renderUpdate(snapshot, service) {
    const view = snapshot.basaltUpdate || {};
    const phase = view.phase || 'idle';
    const checking = state.updateAction === 'check' || phase === 'checking';
    const pendingPhases = [
      'checking',
      'downloading',
      'verifying',
      'extracting',
      'installing',
      'dependencies',
      'finalizing',
      'cleaning',
    ];
    const pending = pendingPhases.includes(phase);
    const busy = snapshot.busy === 'update' || !!state.updateAction;
    const serviceRunning = !!(service.online || snapshot.managed);
    let tone = 'idle';
    let badge = '未检查';
    if (checking) {
      tone = 'warn';
      badge = '检查中…';
    } else if (phase === 'up_to_date') {
      tone = 'ok';
      badge = '已是最新';
    } else if (phase === 'done') {
      tone = 'ok';
      badge = '更新完成';
    } else if (phase === 'error') {
      tone = 'bad';
      badge = '更新失败';
    } else if (pending) {
      tone = 'warn';
      badge = '更新中…';
    } else if (phase === 'available' || view.available) {
      tone = 'warn';
      badge = '可更新';
    }
    ui.updateBadge.dataset.tone = tone;
    ui.updateBadge.textContent = badge;
    ui.updateCurrent.textContent = view.currentVersion
      ? `v${view.currentVersion}`
      : (checking ? '读取中…' : '未检查');
    ui.updateCurrentNote.textContent = view.currentVersion
      ? '本机 bin\\basalt.exe 报告的版本'
      : '点击“检查更新”读取本机版本';
    ui.updateLatest.textContent = view.latestVersion
      ? `v${view.latestVersion}`
      : (checking ? '检查中…' : '未检查');
    const releaseDate = formatReleaseDate(view.publishedAt);
    ui.updateLatestNote.textContent = view.latestVersion
      ? (releaseDate ? `官方发布于 ${releaseDate}` : '来源：GitHub 官方 Release')
      : '来源：github.com/jesdga95/basalt';

    const releaseUrl = typeof view.releaseUrl === 'string' ? view.releaseUrl : '';
    if (releaseUrl) {
      ui.updateReleaseLink.href = releaseUrl;
      ui.updateReleaseLink.hidden = false;
    } else {
      ui.updateReleaseLink.removeAttribute('href');
      ui.updateReleaseLink.hidden = true;
    }

    ui.checkUpdateButton.disabled = !!busy;
    ui.checkUpdateButton.classList.toggle('is-busy', checking);
    ui.checkUpdateButton.textContent = checking ? '正在检查…' : '检查更新';
    const installVisible = !!view.available && phase !== 'done';
    ui.installUpdateButton.hidden = !installVisible;
    ui.installUpdateButton.textContent = view.latestVersion
      ? `更新到 v${view.latestVersion}`
      : '更新 Basalt';
    ui.installUpdateButton.disabled = !!busy || serviceRunning || checking;
    ui.installUpdateButton.title = serviceRunning ? '请先停止 Basalt 服务再更新' : '';

    const showProgress = checking || pending;
    ui.updateProgressRow.hidden = !showProgress;
    if (showProgress) {
      const percent = Number.isFinite(view.progressPercent) ? clampPercent(view.progressPercent) : null;
      if (phase === 'downloading' && percent !== null) {
        ui.updateProgress.classList.remove('is-indeterminate');
        ui.updateProgress.value = percent;
        ui.updateProgressText.textContent = `${Math.round(percent)}%`;
      } else {
        ui.updateProgress.classList.add('is-indeterminate');
        ui.updateProgress.removeAttribute('value');
        ui.updateProgressText.textContent = checking ? '查询中' : '处理中';
      }
    }

    let message = typeof view.message === 'string' ? view.message : '';
    if (checking) {
      message = '正在检查 Basalt 官方最新版本…';
    }
    if (!message) {
      message = '点击“检查更新”读取当前版本并查询官方最新 Release。更新前需要先停止 Basalt 服务。';
    }
    if (serviceRunning && view.available && !busy) {
      message = `检测到 Basalt 服务正在运行，请先点击“停止服务”再更新。\n${message}`;
    }
    ui.updateMessage.textContent = message;
    ui.updateMessage.classList.toggle('is-error', phase === 'error' && !checking);
    ui.updateMessage.classList.toggle('is-success', phase === 'done');
    ui.updateCard.dataset.phase = phase;
  }

  function schedulePreview(delay = 220) {
    window.clearTimeout(state.previewTimer);
    state.previewTimer = window.setTimeout(refreshCommandPreview, delay);
  }

  async function refreshCommandPreview() {
    if (!state.bootstrapped) {
      return;
    }
    const seq = ++state.previewSeq;
    try {
      const data = await rpc('get_command', { config: readFormConfig() });
      if (seq !== state.previewSeq) {
        return;
      }
      ui.commandPreview.textContent = data.command || '';
    } catch (error) {
      if (seq === state.previewSeq) {
        ui.commandPreview.textContent = `无法生成命令预览：${error.message || error}`;
      }
    }
  }

  function onFormEdited() {
    if (!state.formHydrated) {
      return;
    }
    window.clearTimeout(state.badgeTimer);
    setBadge('正在保存…', 'is-saving');
    schedulePreview();
    window.clearTimeout(state.autoSaveTimer);
    state.autoSaveTimer = window.setTimeout(() => saveForm(false), 450);
  }

  async function saveForm(notify = false) {
    if (!state.bootstrapped) {
      return;
    }
    if (notify) {
      state.saveNotify = true;
    }
    if (state.saveInFlight) {
      state.saveQueued = true;
      return;
    }
    state.saveInFlight = true;
    try {
      do {
        state.saveQueued = false;
        const showSavedToast = notify || state.saveNotify;
        try {
          await rpc('save_config', { config: readFormConfig() });
          setBadge('已保存', 'is-saved');
          window.clearTimeout(state.badgeTimer);
          state.badgeTimer = window.setTimeout(() => {
            if (!state.saveInFlight) {
              setBadge('更改会自动保存', '');
            }
          }, 2200);
          if (showSavedToast) {
            state.saveNotify = false;
            showToast('配置已保存', 'success', 2600);
          }
        } catch (error) {
          state.saveNotify = false;
          setBadge('保存失败', 'is-error');
          showToast(error.message || '保存配置失败', 'error', 6000);
          break;
        }
      } while (state.saveQueued);
    } finally {
      state.saveInFlight = false;
    }
  }

  async function pickRoot() {
    if (state.operation) {
      return;
    }
    state.operation = 'dialog';
    render();
    try {
      window.clearTimeout(state.badgeTimer);
      setBadge('正在选择目录…', 'is-saving');
      const data = await rpc('pick_root', { config: readFormConfig() });
      if (!data.cancelled && data.snapshot) {
        applyHydration(data.snapshot);
        showToast('Basalt 安装目录已更新', 'success', 2800);
      } else {
        setBadge('更改会自动保存', '');
      }
    } catch (error) {
      setBadge('更改会自动保存', '');
      showToast(error.message || '选择目录失败', 'error', 6000);
    } finally {
      state.operation = null;
      render();
    }
  }

  async function refreshModels() {
    if (state.operation) {
      return;
    }
    state.operation = 'dialog';
    render();
    try {
      const data = await rpc('refresh_models', { config: readFormConfig() });
      if (data.snapshot) {
        applyHydration(data.snapshot);
        const count = Array.isArray(data.snapshot.models) ? data.snapshot.models.length : 0;
        showToast(count ? `模型列表已刷新（${count} 个）` : '没有找到 .basalt 模型', count ? 'success' : 'info', 2800);
      }
    } catch (error) {
      showToast(error.message || '刷新模型列表失败', 'error', 6000);
    } finally {
      state.operation = null;
      render();
    }
  }

  async function startFlow() {
    if (state.operation || !state.snapshot || state.snapshot.busy) {
      return;
    }
    state.operation = 'start';
    render();
    let force = false;
    try {
      while (true) {
        try {
          const data = await rpc('start_service', { config: readFormConfig(), force });
          if (data.attached) {
            showToast(data.message || '已复用运行中的 Basalt 服务', 'success', 4200);
          } else {
            showToast(data.message || '已启动服务，正在等待模型就绪。', 'info', 3600);
          }
          switchTab('console');
          break;
        } catch (error) {
          if (error.code === 'confirm_start' && !force) {
            state.operation = null;
            render();
            const confirmed = await askConfirm({
              title: '端口已被占用',
              message: error.message,
              confirmLabel: '仍然启动',
              cancelLabel: '取消',
              tone: 'warn',
            });
            if (!confirmed) {
              break;
            }
            state.operation = 'start';
            render();
            force = true;
            continue;
          }
          showToast(error.message || '启动服务失败', 'error', 7000);
          if (error.code === 'invalid') {
            switchTab('launcher');
          }
          break;
        }
      }
    } finally {
      if (state.operation === 'start') {
        state.operation = null;
        render();
      }
    }
  }

  async function stopFlow() {
    if (state.operation || !state.snapshot) {
      return;
    }
    state.operation = 'stop';
    render();
    let force = false;
    try {
      while (true) {
        try {
          const data = await rpc('stop_service', { config: readFormConfig(), force });
          if (data.message) {
            showToast(
              data.message,
              data.skipped ? 'info' : 'success',
              data.skipped ? 5600 : 3200
            );
          }
          if (!data.skipped) {
            state.stopCooldownUntil = Date.now() + 2400;
          }
          break;
        } catch (error) {
          if (error.code === 'confirm_stop' && !force) {
            state.operation = null;
            render();
            const confirmed = await askConfirm({
              title: '停止外部 Basalt 服务',
              message: error.message,
              confirmLabel: '停止 Basalt',
              cancelLabel: '取消',
              tone: 'danger',
            });
            if (!confirmed) {
              break;
            }
            state.operation = 'stop';
            render();
            force = true;
            continue;
          }
          showToast(error.message || '停止服务失败', 'error', 7000);
          break;
        }
      }
    } finally {
      if (state.operation === 'stop') {
        state.operation = null;
        render();
      }
    }
  }

  async function doctorFlow() {
    if (state.operation || !state.snapshot || state.snapshot.busy) {
      return;
    }
    state.operation = 'doctor';
    render();
    try {
      const data = await rpc('run_doctor', { config: readFormConfig() });
      const doctor = data.doctor;
      if (doctor && doctor.success) {
        showToast('doctor 预检通过', 'success', 3600);
      } else if (doctor && doctor.timedOut) {
        showToast('doctor 执行超过 180 秒，已终止。', 'error', 6500);
      } else {
        showToast('doctor 已结束，发现了需要关注的问题。', 'error', 6000);
      }
    } catch (error) {
      showToast(error.message || 'doctor 执行失败', 'error', 7000);
      if (error.code === 'invalid') {
        switchTab('launcher');
      }
    } finally {
      state.operation = null;
      render();
    }
  }

  async function checkBasaltUpdate() {
    if (state.updateAction || !state.snapshot || state.snapshot.busy) {
      return;
    }
    state.updateAction = 'check';
    render();
    try {
      const data = await rpc('check_basalt_update', { config: readFormConfig() });
      const update = data.update || {};
      if (update.available) {
        showToast(`发现 Basalt 新版本 v${update.latestVersion}`, 'success', 4200);
      } else {
        showToast(`当前已是最新版本 v${update.latestVersion}`, 'success', 3600);
      }
    } catch (error) {
      showToast(error.message || '检查 Basalt 更新失败', 'error', 7000);
    } finally {
      state.updateAction = null;
      render();
    }
  }

  async function installBasaltUpdate() {
    if (state.updateAction || !state.snapshot) {
      return;
    }
    const snapshot = state.snapshot;
    const view = snapshot.basaltUpdate || {};
    if (snapshot.managed || (snapshot.health && ['ready', 'loading'].includes(snapshot.health.state))) {
      showToast('请先停止 Basalt 服务再更新。', 'error', 5200);
      return;
    }
    if (!view.available) {
      return;
    }
    const current = view.currentVersion ? `v${view.currentVersion}` : '当前版本';
    const latest = view.latestVersion ? `v${view.latestVersion}` : '新版本';
    const confirmed = await askConfirm({
      title: '更新 Basalt 引擎',
      message: `将把 Basalt 从 ${current} 更新到 ${latest}。\n\n更新会替换 bin、serve 等程序文件并运行 uv sync --frozen。models 目录不会改动；失败时会自动回滚旧程序文件。\n\n请保持网络连接，继续吗？`,
      confirmLabel: `更新到 ${latest}`,
      cancelLabel: '取消',
      tone: 'warn',
    });
    if (!confirmed) {
      return;
    }
    state.updateAction = 'install';
    render();
    try {
      const data = await rpc('install_basalt_update', { config: readFormConfig() });
      showToast(data.message || 'Basalt 更新完成', 'success', 5000);
    } catch (error) {
      showToast(error.message || 'Basalt 更新失败', 'error', 9000);
    } finally {
      state.updateAction = null;
      render();
    }
  }

  async function copyStartCommand() {
    try {
      const data = await rpc('prepare_copy', { config: readFormConfig() });
      const copied = await copyText(data.command || '');
      if (!copied) {
        showToast('复制失败，请从命令预览中手动复制。', 'error', 5000);
        return;
      }
      showToast('启动命令已复制到剪贴板', 'success', 2800);
    } catch (error) {
      showToast(error.message || '无法复制启动命令', 'error', 6000);
      if (error.code === 'invalid') {
        switchTab('launcher');
      }
    }
  }

  async function copyText(text) {
    try {
      if (navigator.clipboard && window.isSecureContext) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch (_) {
      // Fall through to the selection based fallback below.
    }
    const proxy = document.createElement('textarea');
    proxy.value = text;
    proxy.setAttribute('readonly', '');
    proxy.setAttribute('aria-hidden', 'true');
    proxy.className = 'clipboard-proxy';
    document.body.append(proxy);
    proxy.select();
    let copied = false;
    try {
      copied = document.execCommand('copy');
    } catch (_) {
      copied = false;
    }
    proxy.remove();
    return copied;
  }

  async function callUtility(action, payload = {}, successMessage = '') {
    try {
      await rpc(action, payload);
      if (successMessage) {
        showToast(successMessage, 'success', 2600);
      }
    } catch (error) {
      showToast(error.message || '操作失败', error.code === 'not_found' ? 'info' : 'error', 6200);
    }
  }

  function switchTab(tabName) {
    if (!['console', 'monitor', 'launcher', 'logs'].includes(tabName)) {
      return;
    }
    for (const tab of ui.tabs) {
      const active = tab.dataset.tab === tabName;
      tab.classList.toggle('is-active', active);
      tab.setAttribute('aria-selected', String(active));
    }
    for (const view of ui.views) {
      const active = view.dataset.view === tabName;
      view.hidden = !active;
      view.classList.toggle('is-active', active);
    }
    if (tabName === 'launcher') {
      schedulePreview(0);
    }
    if (tabName === 'logs' && ui.autoScrollToggle.checked) {
      window.requestAnimationFrame(() => {
        ui.launcherLog.scrollTop = ui.launcherLog.scrollHeight;
        ui.serviceLog.scrollTop = ui.serviceLog.scrollHeight;
      });
    }
  }

  function showToast(message, tone = 'info', duration = 4600) {
    const toast = document.createElement('div');
    toast.className = `toast ${tone}`;
    toast.setAttribute('role', tone === 'error' ? 'alert' : 'status');
    const mark = document.createElement('span');
    mark.className = 'toast-mark';
    mark.setAttribute('aria-hidden', 'true');
    const copy = document.createElement('span');
    copy.textContent = String(message || '');
    toast.append(mark, copy);
    ui.toastStack.append(toast);
    while (ui.toastStack.children.length > 5) {
      ui.toastStack.firstElementChild.remove();
    }
    window.setTimeout(() => {
      toast.classList.add('is-leaving');
      window.setTimeout(() => toast.remove(), 230);
    }, duration);
  }

  function askConfirm({ title, message, confirmLabel = '确认', cancelLabel = '取消', tone = 'warn' }) {
    return new Promise((resolve) => {
      if (state.modal) {
        resolveModal(false);
      }
      state.modal = { resolve, previousFocus: document.activeElement };
      ui.modalTitle.textContent = title;
      ui.modalMessage.textContent = message;
      ui.modalConfirm.textContent = confirmLabel;
      ui.modalCancel.textContent = cancelLabel;
      ui.modalBadge.dataset.tone = tone;
      ui.modalBadge.textContent = tone === 'danger' ? '×' : '!';
      ui.modalBackdrop.hidden = false;
      window.setTimeout(() => ui.modalConfirm.focus(), 0);
    });
  }

  function resolveModal(result) {
    const modal = state.modal;
    if (!modal) {
      return;
    }
    state.modal = null;
    ui.modalBackdrop.hidden = true;
    modal.resolve(result);
    if (modal.previousFocus && typeof modal.previousFocus.focus === 'function') {
      window.setTimeout(() => {
        try {
          modal.previousFocus.focus();
        } catch (_) {
          // The previous control may have been hidden while the modal was open.
        }
      }, 0);
    }
  }

  function bindEvents() {
    for (const tab of ui.tabs) {
      tab.addEventListener('click', () => switchTab(tab.dataset.tab));
    }
    ui.formStart.addEventListener('click', startFlow);
    ui.formStop.addEventListener('click', stopFlow);
    ui.doctorButton.addEventListener('click', doctorFlow);
    ui.checkUpdateButton.addEventListener('click', checkBasaltUpdate);
    ui.installUpdateButton.addEventListener('click', installBasaltUpdate);
    ui.pickRootButton.addEventListener('click', pickRoot);
    ui.refreshModelsButton.addEventListener('click', refreshModels);
    ui.saveConfigButton.addEventListener('click', () => saveForm(true));
    ui.copyCommandButton.addEventListener('click', copyStartCommand);
    ui.openBrowserButton.addEventListener('click', () => {
      callUtility('open_browser', { config: readFormConfig() });
    });
    ui.openLogButton.addEventListener('click', async () => {
      await callUtility('open_console_log', {});
    });
    ui.openEngineDirButton.addEventListener('click', async () => {
      await callUtility('open_engine_log_dir', {});
    });
    ui.logsOpenLogButton.addEventListener('click', async () => {
      await callUtility('open_console_log', {});
    });
    ui.logsOpenEngineDirButton.addEventListener('click', async () => {
      await callUtility('open_engine_log_dir', {});
    });

    ui.configForm.addEventListener('submit', (event) => event.preventDefault());
    const editable = [
      ui.rootInput,
      ui.modelSelect,
      ui.contextInput,
      ui.kvSelect,
      ui.portInput,
      ui.extraInput,
      ui.specInput,
      ui.kvResidentInput,
      ui.vramReserveMibInput,
      ui.ramReserveMibInput,
      ui.updateProxyInput,
    ];
    for (const element of editable) {
      element.addEventListener('input', onFormEdited);
      element.addEventListener('change', onFormEdited);
    }

    ui.consoleFrame.addEventListener('load', () => {
      const snapshot = state.snapshot;
      if (!snapshot || !snapshot.health || snapshot.health.state !== 'ready') {
        return;
      }
      if (!state.iframeTarget) {
        return;
      }
      const currentSource = ui.consoleFrame.getAttribute('src') || '';
      if (currentSource !== state.iframeTarget) {
        return;
      }
      state.iframeLoaded = true;
      ui.consoleShell.classList.add('is-live');
    });

    window.addEventListener('basalt-update-close-blocked', () => {
      showToast('正在更新 Basalt，请等待完成后再关闭窗口。', 'error', 5000);
    });

    ui.modalCancel.addEventListener('click', () => resolveModal(false));
    ui.modalConfirm.addEventListener('click', () => resolveModal(true));
    ui.modalBackdrop.addEventListener('click', (event) => {
      if (event.target === ui.modalBackdrop) {
        resolveModal(false);
      }
    });
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && state.modal) {
        event.preventDefault();
        resolveModal(false);
      }
    });
  }

  async function boot() {
    bindEvents();
    try {
      if (!window.ipc || typeof window.ipc.postMessage !== 'function') {
        throw new Error('当前 WebView 没有提供 IPC 通道，无法连接 Rust 内核。');
      }
      const data = await rpc('bootstrap');
      state.bootstrapped = true;
      applyHydration(data.snapshot);
      const snapshot = data.snapshot;
      const serviceOnline = snapshot.health
        && (snapshot.health.state === 'ready' || snapshot.health.state === 'loading');
      const initialTab = snapshot.managed || serviceOnline ? 'console' : 'launcher';
      switchTab(initialTab);
      if (state.queuedState) {
        const queued = state.queuedState;
        state.queuedState = null;
        applySnapshot(queued);
      }
    } catch (error) {
      state.bootstrapped = false;
      ui.consoleGlyph.dataset.state = 'error';
      ui.consoleTitle.textContent = '无法连接启动器内核';
      ui.consoleDesc.textContent = error && error.message ? error.message : String(error);
      ui.consolePrimary.hidden = true;
      ui.consoleSecondary.hidden = true;
      ui.consoleProgress.hidden = true;
      ui.consoleFootnote.textContent = '请关闭窗口后重新启动 Basalt 桌面启动器。';
      ui.statusText.textContent = '启动器内核未响应';
      ui.statusPill.dataset.tone = 'bad';
      ui.footerModel.textContent = '无法读取配置';
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot, { once: true });
  } else {
    boot();
  }
})();
