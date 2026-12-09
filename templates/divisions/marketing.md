---
key: marketing
manager: DIV-PRJ
default: campaign
departments:
  - { key: content, template: marketing, name: "Content", roles: [MKT-HEAD, MKT-WRITE, MKT-EDIT, MKT-SOCIAL, MKT-SEO] }
  - { key: video, template: video_production, name: "Video production" }
  - { key: management, template: marketing, name: "Management", roles: [MKT-HEAD, MKT-PM] }
pipelines:
  - key: campaign
    name: "Campaign"
    stages:
      - { key: brief, department: management, name: "Brief and goal" }
      - { key: text, department: content, name: "Text" }
      - { key: video, department: video, name: "Video" }
      - { key: publish, department: content, name: "Publication" }
    links:
      - { from: brief, to: text, kind: next }
      - { from: text, to: video, kind: next }
      - { from: text, to: publish, kind: next }
      - { from: video, to: publish, kind: next }
      - { from: video, to: text, kind: return }
---
Management sets the brief and the goal, Content writes the text, Video production makes the video when the campaign has one, and Content publishes. A video that needs another script goes back to Content.
