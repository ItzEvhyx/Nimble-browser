// Both the Linux isolated world and the WebView2/WKWebView script install
// this inside their YouTube-only block. A click, mute, or seek can mutate
// player classes synchronously. Never repeat those actions in a microtask.
let observedPlayer = null;
let mutedVideo = null;
let savedMuted = false;
let lastSeek = '';
let skipped = new WeakSet();
let adActive = false;
let pending = 0;
let retry = 0;
let retries = 0;

function endAd() {
  if (mutedVideo) {
    try { mutedVideo.muted = savedMuted; } catch (_) {}
    mutedVideo = null;
  }
  lastSeek = '';
  skipped = new WeakSet();
  adActive = false;
}

function checkPlayer() {
  pending = 0;
  const player = observedPlayer;
  if (!player || !player.isConnected || !player.classList.contains('ad-showing')) {
    if (adActive) endAd();
    return;
  }
  if (!adActive) {
    adActive = true;
    reportBlock('youtube.com');
  }
  const skip = player.querySelector(
    '.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern'
  );
  if (skip && !skip.disabled && !skipped.has(skip) && skip.offsetParent !== null) {
    skipped.add(skip);
    try { skip.click(); } catch (_) {}
    if (!player.isConnected || !player.classList.contains('ad-showing')) {
      endAd();
      return;
    }
  }
  const video = player.querySelector('video');
  if (!video) return;
  if (mutedVideo !== video) {
    if (mutedVideo) {
      try { mutedVideo.muted = savedMuted; } catch (_) {}
    }
    mutedVideo = video;
    savedMuted = video.muted;
    lastSeek = '';
  }
  if (!video.muted) {
    try { video.muted = true; } catch (_) {}
  }
  if (Number.isFinite(video.duration) && video.duration > 0.25 && video.readyState >= 2) {
    const sig = (video.currentSrc || '') + '|' + video.duration.toFixed(2);
    if (sig !== lastSeek && video.currentTime < video.duration - 0.25) {
      lastSeek = sig;
      try { video.currentTime = Math.max(0, video.duration - 0.05); } catch (_) {}
    }
  }
}

function scheduleCheck() {
  if (!pending) pending = window.setTimeout(checkPlayer, 32);
}
const playerObserver = new MutationObserver(scheduleCheck);
function attachPlayerObserver() {
  window.clearTimeout(retry);
  const player = document.querySelector('.html5-video-player');
  if (observedPlayer !== player) {
    playerObserver.disconnect();
    if (adActive) endAd();
    observedPlayer = player;
    if (player) playerObserver.observe(player, { attributes: true, attributeFilter: ['class'] });
  }
  if (player) {
    scheduleCheck();
  } else if (retries++ < 25) {
    retry = window.setTimeout(attachPlayerObserver, 400);
  }
}

window.addEventListener('yt-navigate-finish', () => {
  retries = 0;
  attachPlayerObserver();
});
if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', attachPlayerObserver, { once: true });
} else {
  attachPlayerObserver();
}
