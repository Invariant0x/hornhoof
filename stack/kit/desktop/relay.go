// The named pipe Docker Desktop would open, carried to the Docker engine that runs in the WSL distribution
// named by WSL, over `docker system dial-stdio` there. A pipe in message mode and the standard input of a
// process both take the end of an input, which `docker exec -i` needs; WSL's forwarding of a TCP port does not.
package main

import (
	"io"
	"log"
	"net"
	"os"
	"os/exec"

	winio "github.com/Microsoft/go-winio"
)

func main() {
	pipe, err := winio.ListenPipe(`\\.\pipe\docker_engine`, &winio.PipeConfig{MessageMode: true, InputBufferSize: 65536, OutputBufferSize: 65536})
	if err != nil {
		log.Fatal(err)
	}
	for {
		client, err := pipe.Accept()
		if err != nil {
			log.Fatal(err)
		}
		go carry(client)
	}
}

func carry(client net.Conn) {
	defer client.Close()
	engine := exec.Command("wsl", "-d", os.Getenv("WSL"), "-u", "root", "--", "docker", "system", "dial-stdio")
	engine.Stdout, engine.Stderr = client, os.Stderr
	input, err := engine.StdinPipe()
	if err == nil {
		err = engine.Start()
	}
	if err != nil {
		log.Print(err)
		return
	}
	go func() {
		io.Copy(input, client)
		input.Close()
	}()
	// The engine has said all once the process ends.
	if err := engine.Wait(); err != nil {
		log.Print(err)
	}
	if c, ok := client.(interface{ CloseWrite() error }); ok {
		c.CloseWrite()
	}
}
