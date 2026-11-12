// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
// The Discovery Engine status page:
//   the events log, the refresh loop and the first fetch.
// A classic script, loaded in order by status.html (ROAD-3748 cut the page's one
// inline script along its panels): its functions and top-level let/const are page
// globals the other status/*.js files share. Edit here, never the OS copy.
    function renderEvents(events) {
      const container = document.getElementById('events-log-container');
      if (!events || events.length === 0) {
        container.innerHTML = `<div class="empty-state">No recent activity events recorded.</div>`;
        return;
      }

      container.innerHTML = events.map(e => {
        let badgeClass = 'badge-muted';
        if (e.category === 'scanner') badgeClass = 'badge-ok';
        else if (e.category === 'death') badgeClass = 'badge-dead';
        else if (e.category === 'launcher') badgeClass = 'badge-orange';
        else if (e.category === 'mdns') badgeClass = 'badge-accent';
        else if (e.category === 'ptp') badgeClass = 'badge-purple';
        else if (e.category === 'dante') badgeClass = 'badge-purple';
        else if (e.category === 'serial') badgeClass = 'badge-accent';

        return `
          <div class="log-item">
            <div class="log-time">${e.iso_time ? e.iso_time.split('T')[1].replace('Z', '') : ''}</div>
            <div style="min-width: 90px;"><span class="badge ${badgeClass}">${e.protocol}</span></div>
            <div class="log-desc">${e.summary}</div>
          </div>
        `;
      }).join('');
    }

    function startRefreshLoop() {
      clearInterval(refreshTimer);
      refreshTimer = setInterval(fetchStatus, refreshIntervalMs);
    }

    function startCountdown() {
      clearInterval(countdownTimer);
      countdownTimer = setInterval(() => {
        if (nextSweepCountdown > 0) {
          nextSweepCountdown--;
          document.getElementById('kpi-countdown').textContent = `next in ${nextSweepCountdown}s`;
        } else {
          nextSweepCountdown = (currentData && currentData.engine && currentData.engine.circling_interval_secs) || 30;
        }
      }, 1000);
    }

    // Initial load
    fetchStatus();
    startRefreshLoop();
    startCountdown();
