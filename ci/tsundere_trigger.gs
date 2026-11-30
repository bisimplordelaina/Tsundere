/**
 * Google Apps Script — gọi GitHub chạy workflow "tsundere" 1 tiếng 1 lần.
 *
 * Cài: dán vào dự án Apps Script, đặt Script Properties GH_REPO ("owner/repo") và GH_TOKEN (fine-grained PAT, Contents: Read and write),
 * rồi chạy setupTsundereTrigger() MỘT LẦN. Xoá các trigger cũ của hàm tsundereTick nếu còn (hàm setup tự xoá).
 */
const DY = {
  EVENT_TYPE: 'drive-new-file',
  EVERY_HOURS: 1,
  MIN_GAP_MIN: 30,       // chống gọi dồn nếu trigger bị bắn lặp
};

function setupTsundereTrigger() {
  ScriptApp.getProjectTriggers().forEach(t => {
    if (t.getHandlerFunction() === 'tsundereTick') ScriptApp.deleteTrigger(t);
  });
  ScriptApp.newTrigger('tsundereTick').timeBased().everyHours(DY.EVERY_HOURS).create();
  Logger.log('Đã tạo trigger tsundereTick: gọi GitHub mỗi ' + DY.EVERY_HOURS + ' giờ.');
}

function tsundereTick() {
  const props = PropertiesService.getScriptProperties();
  const lastAt = Number(props.getProperty('DY_LAST_AT') || 0);
  if (Date.now() - lastAt < DY.MIN_GAP_MIN * 60 * 1000) return;                   // chưa đủ giãn cách
  const res = UrlFetchApp.fetch('https://api.github.com/repos/' + props.getProperty('GH_REPO') + '/dispatches', {
    method: 'post',
    contentType: 'application/json',
    headers: {
      Authorization: 'Bearer ' + props.getProperty('GH_TOKEN'),
      Accept: 'application/vnd.github+json',
      'X-GitHub-Api-Version': '2022-11-28',
    },
    payload: JSON.stringify({ event_type: DY.EVENT_TYPE }),
    muteHttpExceptions: true,
  });
  if (res.getResponseCode() !== 204) {
    throw new Error('GitHub trả về ' + res.getResponseCode() + ': ' + res.getContentText());
  }
  props.setProperty('DY_LAST_AT', String(Date.now()));
}
