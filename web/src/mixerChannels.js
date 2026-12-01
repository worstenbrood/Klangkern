export function groupMixerChannels(channels, stereo) {
  const size = stereo ? 2 : 1;
  const groups = [];
  for (let index = 0; index < channels.length; index += size) {
    groups.push(channels.slice(index, index + size));
  }
  return groups;
}

export const channelPairLabel = channels => channels.map(channel => channel.id).join('/');
export const stereoSide = index => index === 0 ? 'L' : 'R';
