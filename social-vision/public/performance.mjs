// Compare only observations attached to the same agent and editorial task.
export function observation(views,retention) {
  if (!Number.isSafeInteger(views) || views<1 || !Number.isFinite(retention) ||
      retention<0 || retention>100) throw Error('Enter views and retention from 0 to 100%.');
  return {views,retention};
}
export function leader(history,task) {
  const measured=history.filter(item=>item.task===task && item.performance);
  if (measured.length<2) return null;
  return measured.sort((a,b)=>b.performance.retention-a.performance.retention ||
    b.performance.views-a.performance.views)[0];
}
