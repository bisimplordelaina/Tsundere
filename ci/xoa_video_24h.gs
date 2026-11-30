/**
 * Google Apps Script — mỗi 24 giờ XÓA VĨNH VIỄN video cũ trong thư mục "sandrone" trên Drive (không vào thùng rác).
 *
 * Xóa video có thời điểm tạo cũ hơn MAX_AGE_HOURS, chỉ trong thư mục chỉ định, chỉ file video (mp4...).
 * KHÔNG THỂ KHÔI PHỤC sau khi xóa -> chạy thử xoaVideoThu() (chỉ ghi log, không xóa) trước.
 *
 * Cài:
 *  1. Dán vào dự án Apps Script. Bên trái chọn Dịch vụ (+) -> thêm "Drive API" (v3, định danh Drive).
 *  2. Script Properties: VIDEO_FOLDER_ID = id thư mục "sandrone" (tsundere tạo tsundere/sandrone). Bỏ trống thì script tìm tsundere/sandrone.
 *  3. Chạy xoaVideoThu() xem log, rồi chạy setupXoaVideoTrigger() MỘT LẦN.
 */
const XV = {
  MAX_AGE_HOURS: 24,
  FOLDER_NAME: 'tsundere',
  SUB_NAME: 'sandrone',
};

function setupXoaVideoTrigger() {
  ScriptApp.getProjectTriggers().forEach(t => {
    if (t.getHandlerFunction() === 'xoaVideo24h') ScriptApp.deleteTrigger(t);
  });
  ScriptApp.newTrigger('xoaVideo24h').timeBased().everyHours(24).create();
  Logger.log('Đã tạo trigger xoaVideo24h (24 giờ/lần).');
}

function xoaVideoThu() { return xoaVideo_(true); }
function xoaVideo24h() { return xoaVideo_(false); }

function videoFolderId_() {
  const id = PropertiesService.getScriptProperties().getProperty('VIDEO_FOLDER_ID');
  if (id) return id;
  const parents = DriveApp.getFoldersByName(XV.FOLDER_NAME);
  while (parents.hasNext()) {
    const subs = parents.next().getFoldersByName(XV.SUB_NAME);
    if (subs.hasNext()) return subs.next().getId();
  }
  throw new Error('Không tìm thấy thư mục ' + XV.FOLDER_NAME + '/' + XV.SUB_NAME + ' (đặt VIDEO_FOLDER_ID).');
}

function xoaVideo_(dryRun) {
  const folderId = videoFolderId_();
  const cutoff = new Date(Date.now() - XV.MAX_AGE_HOURS * 3600 * 1000).toISOString();
  const q = "'" + folderId + "' in parents and trashed = false and (mimeType contains 'video/' or mimeType = 'text/plain') and createdTime < '" + cutoff + "'";
  let token = null, n = 0, fail = 0;
  do {
    const res = Drive.Files.list({ q: q, fields: 'nextPageToken, files(id, name, createdTime)', pageSize: 100, pageToken: token });
    (res.files || []).forEach(f => {
      if (dryRun) { Logger.log('[THỬ] sẽ xóa: ' + f.name + ' (' + f.createdTime + ')'); n++; return; }
      try {
        Drive.Files.remove(f.id);            // xóa vĩnh viễn, bỏ qua thùng rác
        n++;
      } catch (e) {
        fail++;
        Logger.log('Lỗi xóa ' + f.name + ': ' + e);
      }
    });
    token = res.nextPageToken;
  } while (token);
  Logger.log((dryRun ? '[THỬ] ' : '') + 'Video cũ hơn ' + XV.MAX_AGE_HOURS + ' giờ: ' + n + (dryRun ? ' file sẽ xóa' : ' file đã xóa vĩnh viễn') + (fail ? ', lỗi ' + fail : '') + '.');
}
