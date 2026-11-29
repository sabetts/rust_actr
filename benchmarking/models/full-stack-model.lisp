(clear-all)

(require-extra "blending")

;; A deterministic multi-modal battery for the benchmark harness.  The task
;; runner supplies window items, sounds, deadlines, and rewards; the model
;; switches among trial types in one session so learning and compilation
;; persist across trials.  See planning/FULL-STACK-MODEL.md for the manifest.

(define-model full-stack

  (sgp :v nil :esc t :epl t :pct nil :ul t :blt t :hear-self nil
       :needs-mouse t :ans .08 :bll .5 :rt -2 :lf .2 :mas 1.5
       :trace-detail medium)

  (chunk-type battery-goal task state target result cue)
  (chunk-type associate word digit)
  (chunk-type number digit name)
  (chunk-type practice key)
  (chunk-type magnitude category value)
  (chunk-type target key value)

  (add-dm
    (assoc-bank ISA associate word bank digit "a")
    (assoc-card ISA associate word card digit "b")
    (assoc-dart ISA associate word dart digit "c")
    (assoc-face ISA associate word face digit "d")

    (n0 ISA number digit 0 name "zero")
    (n1 ISA number digit 1 name "one")
    (n2 ISA number digit 2 name "two")
    (n3 ISA number digit 3 name "three")
    (n4 ISA number digit 4 name "four")
    (n5 ISA number digit 5 name "five")

    (mag2 ISA magnitude category size value 2)
    (mag4 ISA magnitude category size value 4)
    (mag6 ISA magnitude category size value 6)
    (mag8 ISA magnitude category size value 8)

    (b1 ISA target key key-1 value 1)
    (b2 ISA target key key-1 value 2)
    (b3 ISA target key key-1 value 3)

    (px ISA practice key x)
    (py ISA practice key y)
    (pz ISA practice key z))

  (define-chunks (key-1 isa chunk) (key-2 isa chunk))

  (set-base-levels
    (n0 10) (n1 10) (n2 10) (n3 10) (n4 10) (n5 10)
    (assoc-bank 5) (assoc-card 5) (assoc-dart 5) (assoc-face 5)
    (mag2 3) (mag4 6) (mag6 4) (mag8 3)
    (b1 5) (b2 5) (b3 5)
    (px 10) (py 10) (pz 10))

  (set-similarities
    (n0 n1 -.1) (n0 n2 -.2) (n0 n3 -.3) (n0 n4 -.4) (n0 n5 -.5)
    (n1 n2 -.1) (n1 n3 -.2) (n1 n4 -.3) (n1 n5 -.4)
    (n2 n3 -.1) (n2 n4 -.2) (n2 n5 -.3)
    (n3 n4 -.1) (n3 n5 -.2)
    (n4 n5 -.1))

  ;; ------------------------------------------------------------- visual
  (p visual-find
     =goal>
       isa    battery-goal
       task   visual
       state  start
       target =target
     ==>
     +visual-location>
     =goal>
       state  attend)

  (p visual-attend
     =goal>
       isa    battery-goal
       task   visual
       state  attend
     =visual-location>
     ?visual>
       state  free
     ==>
     +visual>
       cmd        move-attention
       screen-pos =visual-location
     =goal>
       state  encode)

  (p visual-encode
     =goal>
       isa    battery-goal
       task   visual
       state  encode
     =visual>
       value  =value
     ==>
     =goal>
       state  respond
       result =value)

  (p visual-key
     =goal>
       isa    battery-goal
       task   visual
       state  respond
       result =value
     ?manual>
       state  free
     ==>
     +manual>
       cmd  press-key
       key  =value
     =goal>
       state  done)

  ;; -------------------------------------------------------------- click
  (p click-find
     =goal>
       isa    battery-goal
       task   click
       state  start
     ?manual>
       state  free
     ==>
     +visual-location>
       :attended nil
       kind  oval
     =goal>
       state  move)

  (p click-move
     =goal>
       isa    battery-goal
       task   click
       state  move
     =visual-location>
     ?visual>
       state  free
     ?manual>
       state  free
     ==>
     +visual>
       cmd        move-attention
       screen-pos =visual-location
     +manual>
       cmd  move-cursor
       loc  =visual-location
     =goal>
       state  press)

  (p click-press
     =goal>
       isa    battery-goal
       task   click
       state  press
     ?manual>
       state  free
     ==>
     +manual>
       cmd  click-mouse
     =goal>
       state  wait)

  (p click-done
     =goal>
       isa    battery-goal
       task   click
       state  wait
       target =target
     ?manual>
       state  free
     ==>
     =goal>
       state  done
       result =target)

  ;; -------------------------------------------------------------- audio
  (p audio-hear
     =goal>
       isa    battery-goal
       task   audio
       state  start
     =aural-location>
       isa       audio-event
       location  external
     ?aural>
       state  free
     ==>
     +aural>
       event  =aural-location
     =goal>
       state  hear)

  (p audio-name
     =goal>
       isa    battery-goal
       task   audio
       state  hear
     =aural>
       isa      sound
       content  =digit
     ?retrieval>
       state  free
     ==>
     +retrieval>
       isa    number
       digit  =digit
     =goal>
       state  name)

  (p audio-speak
     =goal>
       isa    battery-goal
       task   audio
       state  name
     =retrieval>
       isa   number
       name  =name
     ?vocal>
       state  free
     ==>
     +vocal>
       cmd     speak
       string  =name
     =goal>
       state  done
       result =name)

  ;; ------------------------------------------------------------- memory
  (p memory-start
     =goal>
       isa    battery-goal
       task   memory
       state  start
       cue    =cue
     ?retrieval>
       state  free
     ==>
     +retrieval>
       isa   associate
       word  =cue
     =goal>
       state  retrieve)

  (p memory-imaginal
     =goal>
       isa    battery-goal
       task   memory
       state  retrieve
       cue    =cue
     =retrieval>
       isa    associate
       word   =cue
       digit  =digit
     ?imaginal>
       state  free
     ==>
     +imaginal>
       isa    associate
       word   =cue
       digit  =digit
     =goal>
       state  respond)

  (p memory-key
     =goal>
       isa    battery-goal
       task   memory
       state  respond
     =imaginal>
       isa    associate
       digit  =digit
     ?manual>
       state  free
     ==>
     +manual>
       cmd  press-key
       key  =digit
     =goal>
       state  done
       result =digit)

  ;; ------------------------------------------------------------ partial
  (p partial-start
     =goal>
       isa    battery-goal
       task   partial
       state  start
       target =probe
     ?retrieval>
       state  free
     ==>
     +retrieval>
       isa    magnitude
       value  =probe
     =goal>
       state  retrieve)

  (p partial-done
     =goal>
       isa    battery-goal
       task   partial
       state  retrieve
     =retrieval>
       isa    magnitude
       value  =value
     ==>
     =goal>
       state  done
       result =value)

  ;; ------------------------------------------------------------- blend
  (p blend-start
     =goal>
       isa    battery-goal
       task   blend
       state  start
     ?blending>
       state  free
       buffer empty
     ==>
     +blending>
       isa  target
       key  key-1
     =goal>
       state  blend)

  (p blend-done
     =goal>
       isa    battery-goal
       task   blend
       state  blend
     =blending>
       isa    target
       value  =value
     ==>
     =goal>
       state  done
       result =value)

  ;; ----------------------------------------------------------- decision
  (p choose-low
     =goal>
       isa    battery-goal
       task   decision
       state  start
       cue    40
     ?manual>
       state  free
     ==>
     +manual>
       cmd  press-key
       key  "a"
     =goal>
       state  done
       result "a")

  (p choose-high
     =goal>
       isa    battery-goal
       task   decision
       state  start
       cue    60
     ?manual>
       state  free
     ==>
     +manual>
       cmd  press-key
       key  "b"
     =goal>
       state  done
       result "b")

  ;; ----------------------------------------------------------- practice
  (p practice-read
     =goal>
       isa    battery-goal
       task   practice
       state  start
       target =key
     ?retrieval>
       state  free
     ==>
     +retrieval>
       isa  practice
       key  =key
     =goal>
       state  respond)

  (p practice-key
     =goal>
       isa    battery-goal
       task   practice
       state  respond
     =retrieval>
       isa  practice
       key  =key
     ?manual>
       state  free
     ==>
     +manual>
       cmd  press-key
       key  =key
     =goal>
       state  done
       result =key))
