//go:build linux

package main

import (
	"context"
	"net"
	"syscall"
	"time"

	"golang.org/x/sys/unix"
)

// listenReusePort 建带 SO_REUSEPORT 的监听器。部署时新槽位可以在旧槽位仍在服务时
// 绑定同一个端口，内核按四元组哈希把新连接分到两边；旧槽收到 SIGTERM 后排空在途
// 请求再退出。这段重叠就是无缝发布与无缝回滚的全部前提（见部署脚本的 A/B 槽逻辑）。
// 前提：同一端口的所有 socket 必须同一 UID——两个槽都由 supervisor 以同一用户启动。
func listenReusePort(addr string) (net.Listener, error) {
	lc := net.ListenConfig{
		KeepAlive: 30 * time.Second,
		Control: func(_, _ string, c syscall.RawConn) error {
			var setErr error
			if err := c.Control(func(fd uintptr) {
				setErr = unix.SetsockoptInt(int(fd), unix.SOL_SOCKET, unix.SO_REUSEPORT, 1)
			}); err != nil {
				return err
			}
			return setErr
		},
	}
	return lc.Listen(context.Background(), "tcp", addr)
}
