package tracker

import "testing"

func TestProposalRequiresOneReviewOutcome(t *testing.T) {
	for _, bad := range []string{`{"steps":[]}`, `{"question":"Who?","steps":[{"title":"Fake"}]}`, `{"criterion":"Ready","done":true}`, `{"steps":[{"title":"A","criterion":"Check"},{"title":"a","criterion":"Check"}]}`, `{"criterion":"Ready"} trailing`} {
		if _, err := ParseProposal(bad); err == nil {
			t.Error(bad)
		}
	}
	for _, ok := range []string{`{"question":"Who will use it?"}`, `{"criterion":"Booking appears on the calendar"}`, `{"steps":[{"title":"Open booking","criterion":"Page loads"},{"title":"Confirm time","criterion":"Receipt shows time"}]}`} {
		if _, err := ParseProposal(ok); err != nil {
			t.Error(err)
		}
	}
}
