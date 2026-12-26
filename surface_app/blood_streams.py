"""Subscribe to the pipe adapter's existing page and iframe network sessions."""
import asyncio


class BloodStreams:
    def __init__(self, browser, options, receive, failure):
        self.browser, self.options = browser, options
        self.receive, self.failure = receive, failure
        self.pending = 0
        self.closed = False

    async def start(self):
        self.connection = await self.browser.new_browser_cdp_session()
        self.connection.on('Surface.streamEvent', self.receive)
        self.connection.on('close', self.disconnected)
        return self

    def disconnected(self, *_):
        if not self.closed:
            self.failure('stream_native_connection_ended')

    async def send(self, method, params=None, session=None):
        if self.closed or self.pending >= self.options.max_pending_events:
            raise ValueError('Stream command capacity unavailable')
        self.pending += 1
        try:
            async with asyncio.timeout(self.options.max_observer_seconds):
                if session is None and method == 'Target.setAutoAttach':
                    return await self.connection.send('Surface.watchStreams')
                # Playwright already enables Network and attaches child targets
                # on these sessions. Leave its debugger state alone.
                if session and method in ('Network.enable', 'Target.setAutoAttach'):
                    return {}
                if session and method == 'Network.streamResourceContent':
                    return await self.connection.send('Surface.streamResourceContent', {
                        'sessionId': session, 'requestId': params['requestId']})
                raise ValueError(f'Unsupported Blood stream command: {method}')
        finally:
            self.pending -= 1

    async def close(self):
        self.closed = True
        await self.connection.detach()
