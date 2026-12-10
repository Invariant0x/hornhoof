package device

import (
	"bufio"
	"encoding/json"
	"errors"
	"io"
	"os/exec"
	"strings"

	"github.com/Invariant0x/hornhoof/v2/launch/internal/plan"
)

// Read only model results and rejected quota windows from the official CLI stream.
func claudeReply(cmd *exec.Cmd, out *probeOutput) error {
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		return err
	}
	if err = cmd.Start(); err != nil {
		return err
	}
	var limit *plan.UsageLimit
	var good bool
	scan := bufio.NewScanner(stdout)
	scan.Buffer(make([]byte, 4096), 2<<20)
	for scan.Scan() {
		var event struct {
			Type, Result string
			IsError      bool `json:"is_error"`
			Info         struct {
				Status, RateLimitType string
				ResetsAt              int64
			} `json:"rate_limit_info"`
		}
		if err = json.Unmarshal(scan.Bytes(), &event); err != nil {
			break
		}
		switch event.Type {
		case "rate_limit_event":
			if event.Info.Status != "rejected" {
				continue
			}
			window := "usage"
			switch event.Info.RateLimitType {
			case "five_hour", "seven_day":
				window = event.Info.RateLimitType
			case "seven_day_opus", "seven_day_sonnet":
				window = "model"
			}
			limit = &plan.UsageLimit{Window: window, ResetsAt: event.Info.ResetsAt}
		case "result":
			if event.IsError {
				out.Write([]byte(event.Result))
			} else if strings.TrimSpace(event.Result) != "" {
				good = true
			}
		}
	}
	stdout.Close()
	waitErr := cmd.Wait()
	if err != nil || scan.Err() != nil {
		return errors.New("invalid Claude response stream")
	}
	if waitErr == nil && good {
		out.nonempty = true
		return nil
	}
	if limit != nil {
		return limit
	}
	if waitErr != nil {
		return waitErr
	}
	return io.ErrUnexpectedEOF
}
