(clear-all)

;; A deterministic multi-modal battery for the benchmark harness.  The task
;; runner supplies window items, sounds, deadlines, and rewards; the model
;; switches among trial types in one session so learning and compilation
;; persist across trials.  See planning/FULL-STACK-MODEL.md for the manifest.

(define-model full-stack

  (sgp :v nil :esc t :epl t :pct nil :ul t :hear-self nil
       :ans .08 :bll .5 :rt -2 :lf .2 :mas 1.5
       :trace-detail medium)

  (chunk-type battery-goal task state target result cue)
  (chunk-type associate word digit)
  (chunk-type number digit name)
  (chunk-type practice key)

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
    (n5 ISA number digit 5 name "five"))

  (set-base-levels
    (n0 10) (n1 10) (n2 10) (n3 10) (n4 10) (n5 10)
    (assoc-bank 5) (assoc-card 5) (assoc-dart 5) (assoc-face 5))

  ;; ------------------------------------------------------------- visual
  (p visual-find
     =goal>
       isa    battery-goal
       task   visual
       state  start
     ==>
     +visual-location>
       :attended nil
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

  ;; ----------------------------------------------------------- practice
  (p practice-read
     =goal>
       isa    battery-goal
       task   practice
       state  start
       target =key
     ?imaginal>
       state  free
     ==>
     +imaginal>
       isa  practice
       key  =key
     =goal>
       state  respond)

  (p practice-key
     =goal>
       isa    battery-goal
       task   practice
       state  respond
     =imaginal>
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
