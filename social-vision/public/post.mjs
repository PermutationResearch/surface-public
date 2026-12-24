// How a draft gets from the drafts page to the phone that posts it.
const apps = {
  Instagram: "com.instagram.android",
  TikTok: "com.zhiliaoapp.musically",
  YouTube: "com.google.android.youtube",
  X: "com.twitter.android",
};
const key = "phone-post";

// A critique is for the owner, not for the post.
export const canPost = (item) => Boolean(item?.draft.trim()) && item.task !== "review";

// Only X takes a post that is text alone. The others need a picture or a clip,
// and a reply needs its post, so those start from what the phone shows.
export function goalFor(platform, task) {
  if (task === "reply")
    return "Reply once to the post that the phone shows in " + platform + ", with the draft. Done when the reply is shown.";
  if (platform === "X")
    return "Open " + apps.X + ", start a new post, put the draft in it and post it once. Done when the post is sent.";
  return "The phone shows a new " + platform + " post that is being prepared. Put the draft in its caption and share it once. Done when it is shared.";
}

export function handOver(job) {
  localStorage.setItem(key, JSON.stringify(job));
}

// Taken once, so that reloading the page does not post again.
export function takeOver() {
  const job = localStorage.getItem(key);
  localStorage.removeItem(key);
  return job && JSON.parse(job);
}
