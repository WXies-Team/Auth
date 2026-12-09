//go:build !linux

package main

import "net"

// 非 Linux（本地开发）没有 SO_REUSEPORT 这条路径：直接普通监听。
func listenReusePort(addr string) (net.Listener, error) {
	return net.Listen("tcp", addr)
}
