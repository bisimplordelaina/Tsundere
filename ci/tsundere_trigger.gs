/**
 * Google Apps Script — gọi GitHub chạy workflow "tsundere" theo nhịp thưa, thay cho trigger 2 phút/lần.
 *
 * Ban ngày (DAY_START..DAY_END giờ VN): mỗi DAY_EVERY_MIN phút. Ban đêm: mỗi NIGHT_EVERY_MIN phút.
 * Không gọi nếu lượt trước (do chính script này gọi) chưa quá MIN_GAP_MIN phút -> không dồn lượt.
 *
 * Cài: dán vào dự án Apps Script, đặt Script Properties GH_REPO ("owner/repo") và GH_TOKEN (fine-grained PAT, Contents: Read and write),
 * rồi chạy setupTsundereTrigger() MỘT LẦN. Xoá trigger cũ chạy 2 phút/lần của hàm cũ nếu còn.
 */
const DY = {
  TZ: 'Asia/Ho_Chi_Minh',
  EVENT_TYPE: 'drive-new-file',
  DAY_START: 6,          // 06:00
  DAY_END: 24,           // đến hết 23:59
  DAY_EVERY_MIN: 30,
  NIGHT_EVERY_MIN: 30,
  MIN_GAP_MIN: 15,
};

function setupTsundereTrigger() {
  ScriptApp.getProjectTriggers().forEach(t => {
    if (t.getHandlerFunction() === 'tsundereTick') ScriptApp.deleteTrigger(t);
  });
  ScriptApp.newTrigger('tsundereTick').timeBased().everyMinutes(5).create();   // 5 phút là đủ mịn cho nhịp 30 phút
  Logger.log('Đã tạo trigger tsundereTick (kiểm tra mỗi 5 phút, gọi GitHub mỗi 30 phút, ngày và đêm như nhau).');
}

function tsundereTick() {
  const props = PropertiesService.getScriptProperties();
  const now = new Date();
  const hour = Number(Utilities.formatDate(now, DY.TZ, 'H'));
  const minuteOfDay = hour * 60 + Number(Utilities.formatDate(now, DY.TZ, 'm'));
  const day = hour >= DY.DAY_START && hour < DY.DAY_END;
  const every = day ? DY.DAY_EVERY_MIN : DY.NIGHT_EVERY_MIN;
  // Trigger chạy mỗi 5 phút: chỉ gọi ở các phút chia hết cho nhịp (lệch tối đa 5 phút do Apps Script không đúng giờ tuyệt đối).
  const slot = Math.floor(minuteOfDay / every);
  const today = Utilities.formatDate(now, DY.TZ, 'yyyyMMdd');
  const key = today + ':' + every + ':' + slot;
  if (props.getProperty('DY_LAST_KEY') === key) return;                         // ô thời gian này đã gọi rồi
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
  props.setProperty('DY_LAST_KEY', key);
  props.setProperty('DY_LAST_AT', String(Date.now()));
}
