(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  let appState = null;
  let currentCaptchaUniCode = '';
  let loginMode = 'password';
  let smsTimerId = null;
  let smsCountdown = 0;

  let currentUpdateInfo = null;
  let availableUpdateInfo = null;
  let currentStagedPath = '';
  let isDownloadingUpdate = false;
  let contextTargetIndex = null;
  let successBannerTimer = null;
  let recentRunLogs = [];
  let latestRunLog = null;
  let runLogUploading = false;
  let runLogUploadFailed = false;
  let runLogUploadError = '';
  let runLogUploadId = '';
  let runLogModalOpen = false;
  const couponPickButtons = Array.from(document.querySelectorAll('.coupon-pick-card'));
  const waveModeButtons = Array.from(document.querySelectorAll('.wave-mode-btn'));
  let currentWaveMode = 'optimized';

  const el = {
    versionLabel: document.getElementById('versionLabel'),
    updateSourceSelect: document.getElementById('updateSourceSelect'),
    updateAvailableBadge: document.getElementById('updateAvailableBadge'),
    checkUpdateBtn: document.getElementById('checkUpdateBtn'),
    accountsRow: document.getElementById('accountsRow'),
    statsGroup: document.getElementById('statsGroup'),
    statOnline: document.getElementById('statOnline'),
    stat9: document.getElementById('stat9'),
    stat10: document.getElementById('stat10'),
    stat11: document.getElementById('stat11'),
    exchangeIdSelect: document.getElementById('exchangeIdSelect'),
    runTimeInput: document.getElementById('runTimeInput'),
    runCountInput: document.getElementById('runCountInput'),
    timeSleepInput: document.getElementById('timeSleepInput'),
    waveModeHint: document.getElementById('waveModeHint'),
    startBtn: document.getElementById('startBtn'),
    stopBtn: document.getElementById('stopBtn'),
    dailyTaskBtn: document.getElementById('dailyTaskBtn'),
    mobileSubwayBtn: document.getElementById('mobileSubwayBtn'),
    qrCodeBtn: document.getElementById('qrCodeBtn'),
    mobileQrOpenBtn: document.getElementById('mobileQrOpenBtn'),
    keepAwakeHint: document.getElementById('keepAwakeHint'),
    mobileTabBar: document.getElementById('mobileTabBar'),
    grabSuccessBanner: document.getElementById('grabSuccessBanner'),
    grabSuccessText: document.getElementById('grabSuccessText'),
    grabSuccessCloseBtn: document.getElementById('grabSuccessCloseBtn'),
    logPanel: document.getElementById('logPanel'),
    uploadRunLogBtn: document.getElementById('uploadRunLogBtn'),
    runLogUploadModal: document.getElementById('runLogUploadModal'),
    runLogUploadSummary: document.getElementById('runLogUploadSummary'),
    runLogUploadStatus: document.getElementById('runLogUploadStatus'),
    runLogUploadCancelBtn: document.getElementById('runLogUploadCancelBtn'),
    runLogUploadConfirmBtn: document.getElementById('runLogUploadConfirmBtn'),
    slotContextMenu: document.getElementById('slotContextMenu'),
    ctxDeleteProfileBtn: document.getElementById('ctxDeleteProfileBtn'),
    // Login modal
    loginModal: document.getElementById('loginModal'),
    modePwdBtn: document.getElementById('modePwdBtn'),
    modeSmsBtn: document.getElementById('modeSmsBtn'),
    loginPhoneInput: document.getElementById('loginPhoneInput'),
    loginPasswordInput: document.getElementById('loginPasswordInput'),
    pwdFieldWrap: document.getElementById('pwdFieldWrap'),
    loginCaptchaImg: document.getElementById('loginCaptchaImg'),
    loginCaptchaInput: document.getElementById('loginCaptchaInput'),
    smsFieldWrap: document.getElementById('smsFieldWrap'),
    loginSmsInput: document.getElementById('loginSmsInput'),
    sendSmsBtn: document.getElementById('sendSmsBtn'),
    loginCancelBtn: document.getElementById('loginCancelBtn'),
    loginSubmitBtn: document.getElementById('loginSubmitBtn'),
    // QR modal
    qrModal: document.getElementById('qrModal'),
    qrCodeImg: document.getElementById('qrCodeImg'),
    qrMoneyText: document.getElementById('qrMoneyText'),
    qrCardText: document.getElementById('qrCardText'),
    qrDeadlineText: document.getElementById('qrDeadlineText'),
    cnt2: document.getElementById('cnt2'),
    cnt4: document.getElementById('cnt4'),
    cnt6: document.getElementById('cnt6'),
    couponList: document.getElementById('couponList'),
    qrCloseBtn: document.getElementById('qrCloseBtn'),
    // Update modal
    updateModal: document.getElementById('updateModal'),
    updateTitle: document.getElementById('updateTitle'),
    updateSubtitle: document.getElementById('updateSubtitle'),
    updateShaLabel: document.getElementById('updateShaLabel'),
    updateNotes: document.getElementById('updateNotes'),
    updateProgressWrap: document.getElementById('updateProgressWrap'),
    updateProgressBar: document.getElementById('updateProgressBar'),
    updateStatusText: document.getElementById('updateStatusText'),
    updateSkipBtn: document.getElementById('updateSkipBtn'),
    updateBrowserBtn: document.getElementById('updateBrowserBtn'),
    updateLaterBtn: document.getElementById('updateLaterBtn'),
    updateActionBtn: document.getElementById('updateActionBtn'),
    // Generic alert/confirm modal
    dialogModal: document.getElementById('dialogModal'),
    dialogTitle: document.getElementById('dialogTitle'),
    dialogMessage: document.getElementById('dialogMessage'),
    dialogCancelBtn: document.getElementById('dialogCancelBtn'),
    dialogOkBtn: document.getElementById('dialogOkBtn'),
  };
  const mobileTabButtons = Array.from(document.querySelectorAll('.mobile-tab-btn'));

  function isAndroidClient() {
    return /Android/i.test(navigator.userAgent || '');
  }

  function isMobileViewport() {
    return window.matchMedia('(max-width: 767px)').matches;
  }

  function todayIso() {
    const d = new Date();
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, '0');
    const day = String(d.getDate()).padStart(2, '0');
    return `${y}-${m}-${day}`;
  }

  function formatBytes(numBytes) {
    const val = Number(numBytes || 0);
    if (!Number.isFinite(val) || val <= 0) return '';
    if (val < 1024) return `${val} B`;
    if (val < 1024 * 1024) return `${(val / 1024).toFixed(1)} KB`;
    return `${(val / (1024 * 1024)).toFixed(1)} MB`;
  }

  function showAlert(title, message) {
    return new Promise((resolve) => {
      el.dialogTitle.textContent = title;
      el.dialogMessage.textContent = message;
      el.dialogCancelBtn.classList.add('hidden');
      el.dialogModal.classList.remove('hidden');
      const cleanup = () => {
        el.dialogModal.classList.add('hidden');
        el.dialogOkBtn.removeEventListener('click', onOk);
        resolve(true);
      };
      const onOk = () => cleanup();
      el.dialogOkBtn.addEventListener('click', onOk);
    });
  }

  function showConfirm(title, message) {
    return new Promise((resolve) => {
      el.dialogTitle.textContent = title;
      el.dialogMessage.textContent = message;
      el.dialogCancelBtn.classList.remove('hidden');
      el.dialogModal.classList.remove('hidden');
      const cleanup = (res) => {
        el.dialogModal.classList.add('hidden');
        el.dialogOkBtn.removeEventListener('click', onOk);
        el.dialogCancelBtn.removeEventListener('click', onCancel);
        resolve(res);
      };
      const onOk = () => cleanup(true);
      const onCancel = () => cleanup(false);
      el.dialogOkBtn.addEventListener('click', onOk);
      el.dialogCancelBtn.addEventListener('click', onCancel);
    });
  }

  function maskDisplayName(name) {
    const text = String(name || '').trim();
    if (!text) return '';
    if (text === '未登录' || text.startsWith('账号')) return text;
    return `${Array.from(text)[0]}**`;
  }

  function appendLog(payload) {
    const prefix = `[${payload.timestamp}] [${maskDisplayName(payload.owner)}]`;
    const message = String(payload.message || '');
    if (message.startsWith('SHOT ')) {
      const line = document.createElement('div');
      line.className = `log-line log-shot${payload.highlight ? ' highlight' : ''}`;

      let summaryText = 'SHOT 诊断详情（点击展开）';
      try {
        const diag = JSON.parse(message.slice(5));
        const shotIndex = diag.shot_index ?? '-';
        const outcome = diag.outcome ?? 'unknown';
        const rtt = Number.isFinite(Number(diag.rtt_ms)) ? ` · RTT ${Number(diag.rtt_ms).toFixed(1)}ms` : '';
        summaryText = `SHOT #${shotIndex} · ${outcome}${rtt} · 点击展开`;
      } catch (_) {}

      const summary = document.createElement('button');
      summary.type = 'button';
      summary.className = 'log-shot-summary';
      summary.textContent = `${prefix} ${summaryText}`;

      const full = document.createElement('div');
      full.className = 'log-shot-full';
      full.textContent = `${prefix} ${message}`;

      summary.addEventListener('click', () => line.classList.toggle('expanded'));
      line.appendChild(summary);
      line.appendChild(full);
      el.logPanel.appendChild(line);
    } else {
      const line = document.createElement('div');
      line.className = payload.highlight ? 'log-line highlight' : 'log-line';
      line.textContent = `${prefix} ${message}`;
      el.logPanel.appendChild(line);
    }
    el.logPanel.scrollTop = el.logPanel.scrollHeight;
  }

  function getActiveProfile() {
    if (!appState || !appState.profiles.length) return null;
    return appState.profiles[appState.active_profile_index] || null;
  }

  function isProfileLoggedIn(profile) {
    return Boolean(
      profile &&
      profile.auth &&
      profile.auth.is_logged_in &&
      profile.auth.login_name &&
      profile.auth.ses_id
    );
  }

  function renderProfileSlots() {
    el.accountsRow.innerHTML = '';
    const profiles = (appState && appState.profiles) || [];
    const activeIdx = appState ? appState.active_profile_index : 0;
    const runningSet = new Set((appState && appState.running_pids) || []);
    const today = todayIso();

    for (let i = 0; i < 3; i++) {
      const p = profiles[i] || null;
      const isActive = Boolean(p && i === activeIdx);
      const loggedIn = isProfileLoggedIn(p);

      const slot = document.createElement('div');
      slot.className = `account-slot${isActive ? ' active' : ''}${loggedIn ? ' logged' : ''}`;

      const avatarWrap = document.createElement('div');
      avatarWrap.className = 'avatar-wrap';

      const avatar = document.createElement('div');
      if (loggedIn) {
        avatar.className = `avatar-circle ${isActive ? 'logged-active' : 'logged-inactive'}`;
        const displayName = maskDisplayName(p.auth.display_name || p.auth.login_name || p.name || `账号${i + 1}`);
        avatar.textContent = displayName.slice(0, 1) || '用';
      } else {
        avatar.className = 'avatar-circle unlogged';
        avatar.textContent = '+';
      }
      avatarWrap.appendChild(avatar);

      if (loggedIn) {
        const closeBtn = document.createElement('button');
        closeBtn.className = 'slot-close-btn';
        closeBtn.type = 'button';
        closeBtn.textContent = '×';
        closeBtn.title = '退出登录';
        closeBtn.addEventListener('click', async (ev) => {
          ev.stopPropagation();
          try {
            const nextState = await invoke('logout_profile', { index: i });
            applyState(nextState, false);
            await showAlert('退出登录', '已清除当前账号的登录状态。');
          } catch (err) {
            await showAlert('无法退出登录', String(err));
          }
        });
        avatarWrap.appendChild(closeBtn);
      }

      const info = document.createElement('div');
      info.className = 'slot-info';

      if (loggedIn) {
        const displayName = maskDisplayName(p.auth.display_name || p.auth.login_name || p.name || `账号${i + 1}`);
        const integral = Number(p.auth.remain_integral || 0);

        const nameEl = document.createElement('div');
        nameEl.className = 'slot-name';
        nameEl.textContent = displayName;
        if (integral > 0) {
          const scoreSpan = document.createElement('span');
          scoreSpan.className = 'slot-integral';
          scoreSpan.textContent = ` | ${integral}分`;
          nameEl.appendChild(scoreSpan);
        }
        info.appendChild(nameEl);

        const done = p.state && p.state.daily_task_done_date === today;
        const taskEl = document.createElement('div');
        taskEl.className = `slot-task${done ? ' done' : ''}`;
        taskEl.textContent = done ? '✅ 任务完成' : '❌ 任务未完成';
        info.appendChild(taskEl);

        const running = runningSet.has(p.id);
        const statusEl = document.createElement('div');
        statusEl.className = `slot-status${running ? ' running' : ''}`;
        statusEl.textContent = running
          ? (isAndroidClient() ? '● 运行中 · 保持前台' : '● 运行中')
          : '● 未运行';
        info.appendChild(statusEl);
      } else {
        const nameEl = document.createElement('div');
        nameEl.className = 'slot-name unlogged';
        nameEl.textContent = `账号${i + 1}`;
        info.appendChild(nameEl);
      }

      slot.appendChild(avatarWrap);
      slot.appendChild(info);

      slot.addEventListener('click', () => handleSlotClick(i));
      slot.addEventListener('contextmenu', (ev) => {
        ev.preventDefault();
        if (!p || i === activeIdx) return;
        contextTargetIndex = i;
        el.slotContextMenu.style.left = `${ev.clientX}px`;
        el.slotContextMenu.style.top = `${ev.clientY}px`;
        el.slotContextMenu.classList.remove('hidden');
      });

      el.accountsRow.appendChild(slot);
    }
  }

  function normalizeWaveMode(value) {
    return value === 'standard' ? 'standard' : 'optimized';
  }

  function applyWaveModeUI() {
    const mode = normalizeWaveMode(currentWaveMode);
    waveModeButtons.forEach((btn) => {
      const active = btn.dataset.waveMode === mode;
      btn.classList.toggle('active', active);
      btn.setAttribute('aria-pressed', active ? 'true' : 'false');
    });
    el.timeSleepInput.disabled = mode !== 'standard';
    if (el.waveModeHint) {
      el.waveModeHint.textContent = mode === 'standard'
        ? '标准模式：按运行间隔等间隔发射（最小 0.05 秒）'
        : '优化模式自动排班：前 10 枪约 100ms 间隔，50ms 起发/下限；运行间隔不参与排班';
    }
  }

  function syncFormFromProfile(resetRunTime) {
    const p = getActiveProfile();
    if (!p) return;
    el.exchangeIdSelect.value = (p.config && p.config.exchange_id) || '10';
    syncCouponPicker();
    el.runCountInput.value = (p.config && p.config.run_count) || '10';
    el.timeSleepInput.value = (p.config && p.config.time_sleep) || '0.1';
    currentWaveMode = normalizeWaveMode(p.config && p.config.wave_mode);
    applyWaveModeUI();
    if (resetRunTime || !el.runTimeInput.value.trim()) {
      el.runTimeInput.value = appState.default_run_time || '';
    }
  }

  function syncCouponPicker() {
    couponPickButtons.forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.value === el.exchangeIdSelect.value);
    });
  }

  function refreshButtons() {
    const p = getActiveProfile();
    const pid = p ? p.id : '';
    const loggedIn = isProfileLoggedIn(p);
    const hasWorker = Boolean(pid && appState && appState.running_pids.includes(pid));
    const hasDaily = Boolean(pid && appState && appState.daily_running_pids.includes(pid));
    const busy = hasWorker || hasDaily;

    el.startBtn.disabled = busy || !loggedIn;
    el.stopBtn.disabled = !hasWorker;
    el.dailyTaskBtn.disabled = busy || !loggedIn;
    el.qrCodeBtn.disabled = !loggedIn;
    el.mobileSubwayBtn.disabled = !loggedIn;
    el.mobileQrOpenBtn.disabled = !loggedIn;
    refreshRunLogButton();
  }

  // ==================== Run Log Upload ====================
  function formatRunLogTime(value) {
    if (!value) return '--';
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return String(value);
    const pad = (n) => String(n).padStart(2, '0');
    return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
  }

  function formatRunLogCount(value) {
    return value === null || value === undefined ? '--' : String(value);
  }

  function exchangeLabel(exchangeId) {
    const map = { '9': '2元券', '10': '4元券', '11': '6元券' };
    const key = String(exchangeId ?? '');
    return map[key] ? `${map[key]} (${key})` : (key || '--');
  }

  function waveModeText(mode) {
    const map = { standard: '标准', optimized: '优化' };
    return map[String(mode)] ? `${map[String(mode)]} (${mode})` : (String(mode || '--'));
  }

  function platformText(platform) {
    const map = { windows: 'Windows', android: 'Android', desktop: '桌面端' };
    return map[String(platform)] || String(platform || '--');
  }

  function formatBreakerReason(reason) {
    if (!reason) return '无';
    const map = {
      sold_out: '已售罄',
      claim_limit_reached: '达到领取上限',
      limit_reached: '达到兑换上限',
      activity_ended: '活动已结束',
      session_expired: '登录会话失效',
      risk_controlled: '风控/限流',
      success_target_reached: '达到目标成功数',
    };
    return map[reason] ? `${map[reason]} (${reason})` : String(reason);
  }

  function refreshRunLogButton() {
    const btn = el.uploadRunLogBtn;
    if (!btn) return;
    const p = getActiveProfile();
    const pid = p ? p.id : '';
    const hasWorker = Boolean(pid && appState && appState.running_pids.includes(pid));
    if (runLogUploading) {
      btn.disabled = true;
      btn.textContent = '正在上传...';
      btn.title = '正在上传运行日志';
      return;
    }
    if (!latestRunLog) {
      btn.disabled = true;
      btn.textContent = '暂无可上传日志';
      btn.title = '完成一次抢券任务后可上传运行日志';
      return;
    }
    if (latestRunLog.uploaded) {
      btn.disabled = true;
      btn.textContent = '已上传';
      btn.title = latestRunLog.upload_id ? `upload_id: ${latestRunLog.upload_id}` : '本次运行日志已上传';
      return;
    }
    if (hasWorker) {
      btn.disabled = true;
      btn.textContent = '任务运行中';
      btn.title = '等待本次抢券任务完成后再上传';
      return;
    }
    if (runLogUploadFailed) {
      btn.disabled = false;
      btn.textContent = '上传失败，重试';
      btn.title = runLogUploadError || '点击重试上传';
      return;
    }
    btn.disabled = false;
    btn.textContent = '上传本次日志';
    btn.title = '确认摘要后上传最近一次抢券运行日志';
  }

  async function loadRecentRunLogs() {
    try {
      const list = await invoke('get_recent_run_logs');
      recentRunLogs = Array.isArray(list) ? list : [];
      const next = recentRunLogs.length ? recentRunLogs[0] : null;
      const previousId = latestRunLog ? latestRunLog.run_id : null;
      latestRunLog = next;
      if (!next || next.run_id !== previousId) {
        if (!runLogUploading) {
          runLogUploadFailed = false;
          runLogUploadError = '';
          runLogUploadId = '';
        }
      }
      if (next && next.uploaded) {
        runLogUploadId = next.upload_id || '';
        runLogUploadFailed = false;
        runLogUploadError = '';
      }
    } catch (_) {
      // Keep previous state; button stays disabled if no record was loaded.
    }
    refreshRunLogButton();
    if (runLogModalOpen) renderRunLogUploadModal();
  }

  function addRunLogSummaryRow(container, label, value) {
    const row = document.createElement('div');
    row.className = 'run-log-summary-row';
    const labelEl = document.createElement('div');
    labelEl.className = 'run-log-summary-label';
    labelEl.textContent = label;
    const valueEl = document.createElement('div');
    valueEl.className = 'run-log-summary-value';
    const text = value === null || value === undefined || value === '' ? '--' : String(value);
    valueEl.textContent = text;
    row.appendChild(labelEl);
    row.appendChild(valueEl);
    container.appendChild(row);
  }

  function setRunLogUploadStatus(text, kind) {
    const statusEl = el.runLogUploadStatus;
    if (!statusEl) return;
    if (!text) {
      statusEl.className = 'run-log-upload-status hidden';
      statusEl.textContent = '';
      return;
    }
    statusEl.className = `run-log-upload-status ${kind || 'info'}`;
    statusEl.textContent = text;
  }

  function renderRunLogUploadStatus() {
    if (runLogUploading) {
      setRunLogUploadStatus('正在上传运行日志，请稍候...', 'info');
      return;
    }
    if (runLogUploadFailed && runLogUploadError) {
      setRunLogUploadStatus(`上传失败：${runLogUploadError}`, 'error');
      return;
    }
    if (latestRunLog && latestRunLog.uploaded) {
      const uploadId = latestRunLog.upload_id || runLogUploadId;
      setRunLogUploadStatus(uploadId ? `上传成功，upload_id：${uploadId}` : '上传成功', 'success');
      return;
    }
    setRunLogUploadStatus('', 'info');
  }

  function updateRunLogModalButtons() {
    const confirmBtn = el.runLogUploadConfirmBtn;
    const cancelBtn = el.runLogUploadCancelBtn;
    if (!confirmBtn || !cancelBtn) return;
    if (runLogUploading) {
      confirmBtn.disabled = true;
      confirmBtn.textContent = '正在上传...';
      cancelBtn.disabled = true;
      cancelBtn.textContent = '取消';
      return;
    }
    cancelBtn.disabled = false;
    if (latestRunLog && latestRunLog.uploaded) {
      confirmBtn.disabled = true;
      confirmBtn.textContent = '已上传';
      cancelBtn.textContent = '关闭';
      return;
    }
    cancelBtn.textContent = '取消';
    confirmBtn.disabled = !latestRunLog;
    confirmBtn.textContent = runLogUploadFailed ? '重试上传' : '确认上传';
  }

  function renderRunLogUploadModal() {
    const summaryEl = el.runLogUploadSummary;
    if (!summaryEl) return;
    summaryEl.innerHTML = '';
    const record = latestRunLog;
    if (record) {
      addRunLogSummaryRow(
        summaryEl,
        '运行时间',
        `${formatRunLogTime(record.started_at)} ~ ${formatRunLogTime(record.finished_at)}`
      );
      addRunLogSummaryRow(summaryEl, '目标时间', formatRunLogTime(record.target_server_time));
      addRunLogSummaryRow(
        summaryEl,
        '版本/平台',
        `v${record.app_version || '--'} · ${platformText(record.platform)}`
      );
      addRunLogSummaryRow(
        summaryEl,
        '配置',
        `券类型 ${exchangeLabel(record.exchange_id)} · 次数 ${formatRunLogCount(record.run_count)} · 间隔 ${formatRunLogCount(record.interval_ms)}ms · 波次 ${waveModeText(record.wave_mode)}`
      );
      addRunLogSummaryRow(
        summaryEl,
        'Shots',
        `排班 ${formatRunLogCount(record.planned_shots)} · 实发 ${formatRunLogCount(record.sent_shots)} · 取消 ${formatRunLogCount(record.cancelled_shots)}`
      );
      addRunLogSummaryRow(summaryEl, '成功数', formatRunLogCount(record.success_count));
      addRunLogSummaryRow(summaryEl, '熔断原因', formatBreakerReason(record.breaker_reason));
      addRunLogSummaryRow(
        summaryEl,
        '主动停止',
        record.cancelled_by_caller === true ? '是' : record.cancelled_by_caller === false ? '否' : '--'
      );
      addRunLogSummaryRow(
        summaryEl,
        '记录内容',
        `shots ${record.shots_count ?? 0} 条 · events ${record.events_count ?? 0} 条 · 校时源 ${record.clock_source || '--'}`
      );
      addRunLogSummaryRow(summaryEl, 'run_id', record.run_id);
      addRunLogSummaryRow(
        summaryEl,
        '上传状态',
        record.uploaded
          ? `已上传${record.upload_id ? ` · ${record.upload_id}` : ''}`
          : '未上传'
      );
    }
    renderRunLogUploadStatus();
    updateRunLogModalButtons();
  }

  function openRunLogUploadModal() {
    if (!latestRunLog) return;
    runLogModalOpen = true;
    renderRunLogUploadModal();
    el.runLogUploadModal.classList.remove('hidden');
  }

  function closeRunLogUploadModal() {
    if (runLogUploading) return;
    runLogModalOpen = false;
    el.runLogUploadModal.classList.add('hidden');
  }

  async function confirmUploadRunLog() {
    if (runLogUploading) return;
    if (!latestRunLog || latestRunLog.uploaded) return;
    const targetRunId = latestRunLog.run_id;
    runLogUploading = true;
    runLogUploadFailed = false;
    runLogUploadError = '';
    renderRunLogUploadModal();
    refreshRunLogButton();
    try {
      const result = await invoke('upload_run_log', { runId: targetRunId });
      runLogUploading = false;
      runLogUploadId = result && result.upload_id ? result.upload_id : '';
      const uploadedAt = (result && result.uploaded_at) || '';
      if (latestRunLog && latestRunLog.run_id === targetRunId) {
        latestRunLog = {
          ...latestRunLog,
          uploaded: true,
          upload_id: runLogUploadId,
          uploaded_at: uploadedAt,
        };
      }
      recentRunLogs = recentRunLogs.map((item) =>
        item.run_id === targetRunId
          ? { ...item, uploaded: true, upload_id: runLogUploadId, uploaded_at: uploadedAt }
          : item
      );
      runLogUploadFailed = false;
      runLogUploadError = '';
      renderRunLogUploadModal();
      refreshRunLogButton();
    } catch (err) {
      runLogUploading = false;
      runLogUploadFailed = true;
      const message = err && err.message ? err.message : String(err);
      runLogUploadError = message || '未知错误';
      renderRunLogUploadModal();
      refreshRunLogButton();
    }
  }

  el.uploadRunLogBtn.addEventListener('click', () => {
    if (runLogUploading) return;
    if (!latestRunLog || latestRunLog.uploaded) return;
    openRunLogUploadModal();
  });
  el.runLogUploadConfirmBtn.addEventListener('click', confirmUploadRunLog);
  el.runLogUploadCancelBtn.addEventListener('click', closeRunLogUploadModal);

  function applyState(nextState, syncForm = true, resetRunTime = false) {
    appState = nextState;
    if (appState && appState.current_version) {
      el.versionLabel.textContent = `v${appState.current_version}`;
    }
    if (appState && appState.update_source) {
      el.updateSourceSelect.value = appState.update_source;
    }
    renderProfileSlots();
    if (syncForm) {
      syncFormFromProfile(resetRunTime);
    }
    refreshButtons();
    const scheduling = Boolean(appState && appState.running_pids && appState.running_pids.length > 0);
    el.keepAwakeHint.classList.toggle('hidden', !(scheduling && isAndroidClient()));
  }

  async function handleSlotClick(index) {
    const prevActive = appState ? appState.active_profile_index : -1;
    const prevCount = appState ? appState.profiles.length : 0;
    try {
      const nextState = await invoke('select_or_create_profile', { index });
      const switched = index !== prevActive || index >= prevCount;
      applyState(nextState, switched, false);

      const active = getActiveProfile();
      if (!isProfileLoggedIn(active)) {
        await openLoginModal();
      } else if (switched) {
        invoke('verify_active_session').then((s) => applyState(s, false)).catch(() => {});
      }
    } catch (err) {
      await showAlert('提示', String(err));
    }
  }

  // ==================== Login Modal ====================
  function switchLoginMode(mode) {
    loginMode = mode;
    el.modePwdBtn.classList.toggle('active', mode === 'password');
    el.modeSmsBtn.classList.toggle('active', mode === 'sms');
    el.pwdFieldWrap.classList.toggle('hidden', mode !== 'password');
    el.smsFieldWrap.classList.toggle('hidden', mode !== 'sms');
  }

  function resetSmsTimer() {
    if (smsTimerId) {
      clearInterval(smsTimerId);
      smsTimerId = null;
    }
    smsCountdown = 0;
    el.sendSmsBtn.disabled = false;
    el.sendSmsBtn.textContent = '获取验证码';
  }

  async function refreshCaptchaImage() {
    try {
      const cap = await invoke('fetch_captcha');
      currentCaptchaUniCode = cap.img_uni_code;
      el.loginCaptchaImg.src = cap.img_data_url;
      return true;
    } catch (err) {
      await showAlert('登录失败', String(err));
      return false;
    }
  }

  async function openLoginModal() {
    currentCaptchaUniCode = '';
    el.loginPhoneInput.value = '';
    el.loginPasswordInput.value = '';
    el.loginCaptchaInput.value = '';
    el.loginSmsInput.value = '';
    resetSmsTimer();
    switchLoginMode('password');

    const ok = await refreshCaptchaImage();
    if (!ok) return;
    el.loginModal.classList.remove('hidden');
    el.loginPhoneInput.focus();
  }

  function formatNowTimestamp() {
    const d = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  }

  function closeLoginModal(logCancel = false) {
    resetSmsTimer();
    el.loginModal.classList.add('hidden');
    if (logCancel) {
      const p = getActiveProfile();
      const owner = maskDisplayName((p && (p.auth.display_name || p.auth.login_name || p.name)) || '未登录');
      appendLog({
        timestamp: formatNowTimestamp(),
        owner,
        message: '已取消登录',
        highlight: false,
      });
    }
  }

  el.loginCaptchaImg.parentElement.addEventListener('click', refreshCaptchaImage);
  el.modePwdBtn.addEventListener('click', () => switchLoginMode('password'));
  el.modeSmsBtn.addEventListener('click', () => switchLoginMode('sms'));
  el.loginCancelBtn.addEventListener('click', () => closeLoginModal(true));

  el.sendSmsBtn.addEventListener('click', async () => {
    const phone = el.loginPhoneInput.value.trim();
    const captcha = el.loginCaptchaInput.value.trim();
    if (!phone) return showAlert('输入错误', '请先输入手机号');
    if (!captcha) return showAlert('输入错误', '请先输入图形验证码');

    el.sendSmsBtn.disabled = true;
    el.sendSmsBtn.textContent = '发送中...';
    try {
      const res = await invoke('send_sms_code', {
        imgUniCode: currentCaptchaUniCode,
        phone,
        imgAuthCode: captcha,
      });
      if (res && res.result === '0') {
        smsCountdown = 60;
        el.sendSmsBtn.textContent = `重新发送(${smsCountdown}s)`;
        smsTimerId = setInterval(() => {
          smsCountdown -= 1;
          if (smsCountdown <= 0) {
            resetSmsTimer();
          } else {
            el.sendSmsBtn.textContent = `重新发送(${smsCountdown}s)`;
          }
        }, 1000);
        await showAlert('发送成功', '短信验证码已发送，请注意查收');
      } else {
        const msg = (res && res.msg) || '发送失败';
        resetSmsTimer();
        await showAlert('发送失败', msg);
      }
    } catch (err) {
      resetSmsTimer();
      await showAlert('发送失败', String(err));
    }
  });

  el.loginSubmitBtn.addEventListener('click', async () => {
    const phone = el.loginPhoneInput.value.trim();
    const password = el.loginPasswordInput.value;
    const captcha = el.loginCaptchaInput.value.trim();
    const smsCode = el.loginSmsInput.value.trim();

    if (loginMode === 'sms' && (!phone || !smsCode)) {
      return showAlert('输入错误', '手机号和短信验证码都必须填写！');
    }
    if (loginMode === 'password' && (!phone || !password || !captcha)) {
      return showAlert('输入错误', '手机号、密码和验证码都必须填写！');
    }

    el.loginSubmitBtn.disabled = true;
    el.loginSubmitBtn.textContent = '登录中...';
    try {
      const nextState = await invoke('submit_login', {
        mode: loginMode,
        imgUniCode: currentCaptchaUniCode,
        phone,
        password,
        imgAuthCode: captcha,
        smsCode,
      });
      closeLoginModal(false);
      applyState(nextState, false);
      await showAlert('登录成功', '登录成功，已自动填入 login_name 和 ses_id。');
    } catch (err) {
      await showAlert('登录失败', String(err));
    } finally {
      el.loginSubmitBtn.disabled = false;
      el.loginSubmitBtn.textContent = '登录';
    }
  });

  // ==================== Config & Tasks ====================
  async function persistConfigInputs() {
    try {
      const nextState = await invoke('update_active_config', {
        exchangeId: el.exchangeIdSelect.value,
        runTime: el.runTimeInput.value,
        runCount: el.runCountInput.value,
        timeSleep: el.timeSleepInput.value,
        waveMode: normalizeWaveMode(currentWaveMode),
      });
      appState = nextState;
    } catch (_) {}
  }

  el.exchangeIdSelect.addEventListener('change', persistConfigInputs);
  couponPickButtons.forEach((btn) => {
    btn.addEventListener('click', () => {
      if (el.exchangeIdSelect.value === btn.dataset.value) return;
      el.exchangeIdSelect.value = btn.dataset.value;
      syncCouponPicker();
      persistConfigInputs();
    });
  });
  waveModeButtons.forEach((btn) => {
    btn.addEventListener('click', () => {
      const mode = normalizeWaveMode(btn.dataset.waveMode);
      if (mode === currentWaveMode) return;
      currentWaveMode = mode;
      applyWaveModeUI();
      persistConfigInputs();
    });
  });
  el.runTimeInput.addEventListener('change', persistConfigInputs);
  el.runCountInput.addEventListener('input', persistConfigInputs);
  el.timeSleepInput.addEventListener('input', persistConfigInputs);

  el.startBtn.addEventListener('click', async () => {
    try {
      const nextState = await invoke('start_exchange', {
        exchangeId: el.exchangeIdSelect.value,
        runTime: el.runTimeInput.value,
        runCount: el.runCountInput.value,
        timeSleep: el.timeSleepInput.value,
        waveMode: normalizeWaveMode(currentWaveMode),
      });
      applyState(nextState, false);
    } catch (err) {
      await showAlert('输入错误', String(err));
    }
  });

  el.stopBtn.addEventListener('click', async () => {
    try {
      const nextState = await invoke('stop_exchange');
      applyState(nextState, false);
    } catch (err) {
      await showAlert('错误', String(err));
    }
  });

  el.dailyTaskBtn.addEventListener('click', async () => {
    try {
      const nextState = await invoke('run_daily_task');
      applyState(nextState, false);
    } catch (err) {
      await showAlert('输入错误', String(err));
    }
  });

  // ==================== QR Modal ====================
  function formatDeadline(raw) {
    if (!raw) return '';
    const num = Number(raw);
    if (!Number.isFinite(num) || num <= 0) return `有效期至: ${raw}`;
    const ms = num > 1e12 ? num : num * 1000;
    const d = new Date(ms);
    if (Number.isNaN(d.getTime())) return `有效期至: ${raw}`;
    const pad = (n) => String(n).padStart(2, '0');
    return `有效期至: ${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  }

  function renderSubwayCoupons(info) {
    const safeInfo = info || {};
    el.cnt2.textContent = String(safeInfo.num_2 ?? 0);
    el.cnt4.textContent = String(safeInfo.num_4 ?? 0);
    el.cnt6.textContent = String(safeInfo.num_6 ?? 0);

    const list = Array.isArray(safeInfo.list) ? safeInfo.list : [];
    el.couponList.innerHTML = '';
    if (!list.length) {
      const empty = document.createElement('div');
      empty.className = 'coupon-empty';
      empty.textContent = '暂无优惠券记录';
      el.couponList.appendChild(empty);
      return;
    }

    for (const item of list) {
      const card = document.createElement('div');
      card.className = 'coupon-item';
      const rows = [
        ['券名称', item.exchange_name || item.award_name || item.award_type || '-'],
        ['领取时间', item.create_time || item.createTime || '-'],
        ['过期时间', item.expire_time || item.expireTime || '-'],
      ];
      for (const [k, v] of rows) {
        const r = document.createElement('div');
        r.className = 'coupon-row';
        const ks = document.createElement('span');
        ks.className = 'coupon-k';
        ks.textContent = k;
        const vs = document.createElement('span');
        vs.className = 'coupon-v';
        vs.textContent = String(v);
        r.appendChild(ks);
        r.appendChild(vs);
        card.appendChild(r);
      }
      el.couponList.appendChild(card);
    }
  }

  async function openQrModal(focusCoupons = false) {
    el.qrCodeBtn.disabled = true;
    el.mobileQrOpenBtn.disabled = true;
    el.mobileSubwayBtn.disabled = true;
    try {
      const data = await invoke('load_qr_code');
      el.qrCodeImg.src = data.qr_data_url;
      el.qrMoneyText.textContent = `余额: ${data.money} 元`;
      el.qrCardText.textContent = data.card_no ? `交通卡号: ${data.card_no}` : '';
      el.qrDeadlineText.textContent = formatDeadline(data.deadline);

      document.querySelectorAll('.coupon-tab').forEach((btn) => {
        btn.classList.toggle('active', btn.dataset.award === '1');
      });
      renderSubwayCoupons(data.subway_info);
      el.qrModal.classList.remove('hidden');
      if (focusCoupons) {
        setTimeout(() => {
          const couponBox = el.qrModal.querySelector('.qr-coupon-box');
          if (couponBox) couponBox.scrollIntoView({ behavior: 'smooth', block: 'center' });
        }, 80);
      }
    } catch (err) {
      await showAlert('获取失败', String(err));
    } finally {
      refreshButtons();
    }
  }

  el.qrCodeBtn.addEventListener('click', () => openQrModal(false));
  el.mobileQrOpenBtn.addEventListener('click', () => openQrModal(false));
  el.mobileSubwayBtn.addEventListener('click', () => openQrModal(true));

  document.querySelectorAll('.coupon-tab').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const awardType = btn.dataset.award;
      if (btn.classList.contains('active')) return;
      document.querySelectorAll('.coupon-tab').forEach((b) => b.classList.toggle('active', b === btn));
      try {
        const info = await invoke('load_subway_tickets', { awardType });
        renderSubwayCoupons(info);
      } catch (_) {
        renderSubwayCoupons({ list: [] });
      }
    });
  });

  el.qrCloseBtn.addEventListener('click', () => el.qrModal.classList.add('hidden'));

  // ==================== Update Modal ====================
  function openUpdateModal(info) {
    currentUpdateInfo = info;
    currentStagedPath = '';
    isDownloadingUpdate = false;

    el.updateTitle.textContent = `发现新版本 v${info.latest_version}`;
    const meta = [`当前版本 v${info.current_version}`];
    const sz = formatBytes(info.size);
    if (sz) meta.push(`更新包 ${sz}`);
    if (info.force) meta.push('重要更新');
    el.updateSubtitle.textContent = meta.join(' · ');

    if (info.sha256) {
      el.updateShaLabel.textContent = `SHA256: ${info.sha256.slice(0, 16)}...${info.sha256.slice(-8)}`;
      el.updateShaLabel.title = info.sha256;
      el.updateShaLabel.classList.remove('hidden');
    } else {
      el.updateShaLabel.classList.add('hidden');
    }

    el.updateNotes.value = info.notes || '暂无更新说明。';
    el.updateProgressWrap.classList.add('hidden');
    el.updateProgressBar.classList.remove('indeterminate');
    el.updateProgressBar.style.width = '0%';
    el.updateStatusText.style.color = '#5f6368';

    if (!info.can_auto_update) {
      if (!info.is_packaged) {
        el.updateStatusText.textContent = '当前为开发环境运行模式，不支持原地替换 EXE；可前往浏览器下载新版。';
      } else if (!info.download_url) {
        el.updateStatusText.textContent = '更新清单未提供下载地址，请稍后再试。';
      } else {
        el.updateStatusText.textContent = '更新清单缺少 SHA256 校验值，出于安全考虑已禁用自动替换，可手动下载。';
      }
    } else {
      el.updateStatusText.textContent = '';
    }

    el.updateSkipBtn.classList.toggle('hidden', Boolean(info.force));
    el.updateSkipBtn.disabled = false;
    el.updateBrowserBtn.classList.add('hidden');
    el.updateLaterBtn.textContent = '暂不更新';
    el.updateActionBtn.textContent = info.can_auto_update ? '立即更新' : '前往下载';
    el.updateActionBtn.disabled = !info.download_url;

    el.updateModal.classList.remove('hidden');
  }

  async function closeUpdateModal() {
    if (isDownloadingUpdate) {
      await invoke('cancel_update_download').catch(() => {});
      isDownloadingUpdate = false;
    }
    el.updateModal.classList.add('hidden');
  }

  el.updateSkipBtn.addEventListener('click', async () => {
    if (!currentUpdateInfo) return;
    await invoke('skip_version', { version: currentUpdateInfo.latest_version }).catch(() => {});
    availableUpdateInfo = null;
    el.updateAvailableBadge.classList.add('hidden');
    el.updateModal.classList.add('hidden');
  });

  el.updateLaterBtn.addEventListener('click', closeUpdateModal);

  el.updateAvailableBadge.addEventListener('click', () => {
    if (availableUpdateInfo) openUpdateModal(availableUpdateInfo);
  });

  el.updateBrowserBtn.addEventListener('click', async () => {
    if (currentUpdateInfo && currentUpdateInfo.download_url) {
      await invoke('open_external_url', { url: currentUpdateInfo.download_url }).catch((e) =>
        showAlert('错误', String(e))
      );
    }
  });

  el.updateActionBtn.addEventListener('click', async () => {
    if (!currentUpdateInfo) return;
    if (!currentUpdateInfo.can_auto_update) {
      if (currentUpdateInfo.download_url) {
        await invoke('open_external_url', { url: currentUpdateInfo.download_url }).catch((e) =>
          showAlert('错误', String(e))
        );
      }
      el.updateModal.classList.add('hidden');
      return;
    }

    const busy =
      appState && (appState.running_pids.length > 0 || appState.daily_running_pids.length > 0);
    if (busy) {
      const ok = await showConfirm(
        '确认更新',
        '当前有抢票或每日任务正在运行，更新完成后需要重启程序并中断任务，是否继续？'
      );
      if (!ok) return;
    }

    isDownloadingUpdate = true;
    el.updateActionBtn.disabled = true;
    el.updateActionBtn.textContent = '下载中...';
    el.updateSkipBtn.disabled = true;
    el.updateBrowserBtn.classList.add('hidden');
    el.updateLaterBtn.textContent = '取消下载';
    el.updateProgressWrap.classList.remove('hidden');
    el.updateStatusText.style.color = '#1a73e8';
    el.updateStatusText.textContent = '正在准备下载...';

    if (currentUpdateInfo.size > 0) {
      el.updateProgressBar.classList.remove('indeterminate');
      el.updateProgressBar.style.width = '0%';
    } else {
      el.updateProgressBar.classList.add('indeterminate');
    }

    try {
      await invoke('start_update_download', {
        downloadUrl: currentUpdateInfo.download_url,
        sha256: currentUpdateInfo.sha256,
        size: Number(currentUpdateInfo.size || 0),
      });
    } catch (err) {
      isDownloadingUpdate = false;
      el.updateActionBtn.disabled = false;
      el.updateActionBtn.textContent = '重试下载';
      el.updateStatusText.style.color = '#d93025';
      el.updateStatusText.textContent = String(err);
    }
  });

  // ==================== Context Menu ====================
  document.addEventListener('click', () => {
    el.slotContextMenu.classList.add('hidden');
  });

  el.ctxDeleteProfileBtn.addEventListener('click', async () => {
    el.slotContextMenu.classList.add('hidden');
    if (contextTargetIndex === null || !appState) return;
    const p = appState.profiles[contextTargetIndex];
    if (!p) return;
    const ok = await showConfirm('删除账号', `确定删除 ${p.name} 吗？此操作不可恢复。`);
    if (!ok) return;
    try {
      const nextState = await invoke('delete_profile', { index: contextTargetIndex });
      applyState(nextState, true, false);
    } catch (err) {
      await showAlert('无法删除', String(err));
    }
  });

  el.checkUpdateBtn.addEventListener('click', async () => {
    el.checkUpdateBtn.disabled = true;
    el.checkUpdateBtn.textContent = '检查中...';
    try {
      await invoke('check_update', { manual: true });
    } catch (err) {
      el.checkUpdateBtn.disabled = false;
      el.checkUpdateBtn.textContent = '检查更新';
      await showAlert('检查更新失败', String(err));
    }
  });

  el.updateSourceSelect.addEventListener('change', async () => {
    const source = el.updateSourceSelect.value;
    el.updateSourceSelect.disabled = true;
    availableUpdateInfo = null;
    el.updateAvailableBadge.classList.add('hidden');
    try {
      const nextState = await invoke('set_update_source', { source });
      applyState(nextState, false);
      el.checkUpdateBtn.disabled = true;
      el.checkUpdateBtn.textContent = '检查中...';
      await invoke('check_update', { manual: false });
    } catch (err) {
      el.checkUpdateBtn.disabled = false;
      el.checkUpdateBtn.textContent = '检查更新';
      el.updateSourceSelect.value = (appState && appState.update_source) || 'server';
      await showAlert('切换更新源失败', String(err));
    } finally {
      el.updateSourceSelect.disabled = false;
    }
  });

  // ==================== Mobile Layout & Notifications ====================
  function setMobileTab(tab) {
    const target = String(tab || 'dashboard');
    document.body.dataset.mobileTab = target;
    mobileTabButtons.forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.mobileTab === target);
    });
  }

  mobileTabButtons.forEach((btn) => {
    btn.addEventListener('click', () => setMobileTab(btn.dataset.mobileTab));
  });

  el.grabSuccessCloseBtn.addEventListener('click', () => {
    el.grabSuccessBanner.classList.add('hidden');
  });

  function showGrabSuccess(payload) {
    if (!isAndroidClient()) return;
    const owner = maskDisplayName((payload && payload.owner) || '');
    const message = (payload && payload.message) || '已中签，请及时查看。';
    el.grabSuccessText.textContent = owner ? `${owner} · ${message}` : message;
    el.grabSuccessBanner.classList.remove('hidden');
    clearTimeout(successBannerTimer);
    successBannerTimer = setTimeout(() => {
      el.grabSuccessBanner.classList.add('hidden');
    }, 8000);
  }

  // ==================== Tauri Events & Init ====================
  async function init() {
    setMobileTab(document.body.dataset.mobileTab || 'dashboard');

    await listen('log-message', (event) => {
      appendLog(event.payload);
    });

    await listen('state-changed', (event) => {
      applyState(event.payload, false);
    });

    await listen('session-expired', async (event) => {
      await showAlert('登录已失效', event.payload.message || '登录会话已失效，请重新登录。');
    });

    await listen('grab-success', (event) => {
      showGrabSuccess(event.payload);
    });

    await listen('stats-updated', (event) => {
      const data = event.payload;
      if (!data || data.stats_enabled === false) {
        el.statsGroup.classList.add('hidden');
        return;
      }
      el.statsGroup.classList.remove('hidden');
      el.statOnline.textContent = String(data.online ?? 0);
      const bt = data.by_type || {};
      el.stat9.textContent = String(bt['9'] ?? 0);
      el.stat10.textContent = String(bt['10'] ?? 0);
      el.stat11.textContent = String(bt['11'] ?? 0);
    });

    await listen('run-log-updated', () => {
      loadRecentRunLogs();
    });

    await listen('update-checked', async (event) => {
      const res = event.payload;
      el.checkUpdateBtn.disabled = false;
      el.checkUpdateBtn.textContent = '检查更新';

      if (!res.ok) {
        if (res.manual) await showAlert('检查更新失败', res.message || '检查更新失败');
        return;
      }
      if (!res.has_update) {
        availableUpdateInfo = null;
        el.updateAvailableBadge.classList.add('hidden');
        if (res.manual) {
          el.checkUpdateBtn.textContent = '已是最新';
          setTimeout(() => {
            el.checkUpdateBtn.textContent = '检查更新';
          }, 1500);
        }
        return;
      }

      const skipped = appState && appState.skipped_version;
      if (!res.manual && !res.force && skipped && skipped === res.latest_version) {
        availableUpdateInfo = null;
        el.updateAvailableBadge.classList.add('hidden');
        return;
      }
      availableUpdateInfo = res;
      el.updateAvailableBadge.classList.remove('hidden');
      el.updateAvailableBadge.title = `发现新版本 v${res.latest_version}，点击查看详情`;
    });

    await listen('update-download-progress', (event) => {
      const { downloaded, total, stage } = event.payload;
      if (total > 0) {
        const pct = Math.min(100, Math.floor((downloaded * 100) / total));
        el.updateProgressBar.classList.remove('indeterminate');
        el.updateProgressBar.style.width = `${pct}%`;
        el.updateStatusText.textContent = `正在下载... ${formatBytes(downloaded)} / ${formatBytes(total)} (${pct}%)`;
      } else {
        el.updateProgressBar.classList.add('indeterminate');
        el.updateStatusText.textContent = stage || `正在下载... ${formatBytes(downloaded)}`;
      }
    });

    await listen('update-download-finished', async (event) => {
      isDownloadingUpdate = false;
      const { ok, staged_path, message } = event.payload;
      if (ok && staged_path) {
        currentStagedPath = staged_path;
        el.updateProgressBar.classList.remove('indeterminate');
        el.updateProgressBar.style.width = '100%';
        el.updateStatusText.style.color = '#1e8e3e';
        el.updateStatusText.textContent = message || '校验通过，正在重启...';
        try {
          await invoke('apply_update_and_restart', {
            stagedPath: currentStagedPath,
            latestVersion: currentUpdateInfo ? currentUpdateInfo.latest_version : '',
          });
        } catch (err) {
          el.updateStatusText.style.color = '#d93025';
          el.updateStatusText.textContent = String(err);
          el.updateLaterBtn.textContent = '关闭';
          el.updateBrowserBtn.classList.remove('hidden');
        }
        return;
      }

      el.updateProgressWrap.classList.add('hidden');
      el.updateActionBtn.disabled = !(currentUpdateInfo && currentUpdateInfo.download_url);
      el.updateActionBtn.textContent = '重试下载';
      el.updateSkipBtn.disabled = Boolean(currentUpdateInfo && currentUpdateInfo.force);
      el.updateLaterBtn.textContent = '关闭';
      el.updateBrowserBtn.classList.toggle('hidden', !(currentUpdateInfo && currentUpdateInfo.download_url));
      el.updateStatusText.style.color = '#d93025';
      el.updateStatusText.textContent = message || '下载失败';
    });

    const initial = await invoke('get_initial_state');
    applyState(initial, true, true);

    await loadRecentRunLogs();

    const active = getActiveProfile();
    if (isProfileLoggedIn(active)) {
      invoke('verify_active_session').then((s) => applyState(s, false)).catch(() => {});
    }
    invoke('check_update', { manual: false }).catch(() => {});
  }

  document.addEventListener('DOMContentLoaded', init);
})();
